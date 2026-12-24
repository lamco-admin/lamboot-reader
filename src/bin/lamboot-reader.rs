//! `lamboot-reader` - CLI front-end for the `lamboot-reader`
//! library, for reading a host's GRUB configuration by hand or from a script.
//! Nothing in LamBoot calls it today.
//!
//! Every subcommand supports `--json` for machine-readable output.
//! Exit codes:
//!
//! * `0` - success
//! * `1` - error (file missing, parse failure, command-line usage error, etc.)
//! * `2` - `compare-cmdline` found drift, and nothing else produces it

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use lamboot_reader::{
    CRATE_VERSION, DefaultGrub, GrubCfg, GrubEnv, GrubEnvError, compare_cmdline,
    parse_default_grub, parse_grub_cfg, parse_grubenv, resolve_default, stale_cfg_default,
};

#[derive(Parser, Debug)]
#[command(
    name = "lamboot-reader",
    version = CRATE_VERSION,
    about = "Parse and reason about GRUB configuration files (grub.cfg, /etc/default/grub, grubenv). Read-only. It answers which entry GRUB would boot and whether its kernel command line has drifted from /etc/default/grub.",
    propagate_version = true,
    after_help = "It reads grub.cfg without running it. `if` blocks, `function`, `source` and `blscfg` aren't evaluated, and the tool prints \"unsupported construct\" on stderr where it can tell that matters. A `set default=` in grub.cfg isn't used either, so answers follow /etc/default/grub and grubenv, and a warning says when grub.cfg's own default disagrees. See the README for the list.\n\nExit status: 0 on success (for compare-cmdline, no drift), 1 on any error including a command-line usage error, 2 when compare-cmdline finds drift.",
)]
struct Cli {
    /// Path to grub.cfg. Defaults to /boot/grub/grub.cfg.
    #[arg(long, global = true, default_value = "/boot/grub/grub.cfg")]
    grub_cfg: PathBuf,

    /// Path to /etc/default/grub.
    #[arg(long, global = true, default_value = "/etc/default/grub")]
    default_grub: PathBuf,

    /// Path to grubenv. Defaults to /boot/grub/grubenv. A missing file counts
    /// as empty, except for the `grubenv` command and for GRUB_DEFAULT=saved.
    #[arg(long, global = true, default_value = "/boot/grub/grubenv")]
    grubenv: PathBuf,

    /// Machine-readable JSON output.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// List every menuentry in grub.cfg, one line each (use --json for titles).
    ListKernels,

    /// Print the menuentry GRUB would boot, from /etc/default/grub and grubenv.
    ///
    /// A selector that matches nothing (a removed kernel's saved id, a number
    /// past the last item, an id that exists only inside a submenu) boots the
    /// first item of the menu level it was searching, as GRUB does. The answer
    /// is printed with a warning. A selector that names a submenu is an error,
    /// because GRUB opens the submenu instead of booting an entry.
    Default,

    /// Print the effective kernel cmdline (resolved default or a
    /// named kernel version).
    Cmdline {
        /// Pick the menuentry whose vmlinuz matches this version
        /// (e.g. `6.17.13-11-pve`). Defaults to the resolved default.
        #[arg(long)]
        kernel: Option<String>,
    },

    /// Compare the resolved entry's cmdline against /etc/default/grub.
    /// Exits 0 on match, 2 on drift.
    CompareCmdline,

    /// Print /etc/default/grub key/value pairs.
    ParseDefaultGrub,

    /// Print grubenv (saved_entry, next_entry, recordfail and any other keys).
    Grubenv,
}

/// Write to stdout without panicking when the reader has gone away.
/// `lamboot-reader list-kernels | head` closes the pipe early, which is not an
/// error. `println!` panics on EPIPE before `main` ever sees an `Err`.
fn write_stdout(args: std::fmt::Arguments<'_>) {
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    if let Err(e) = stdout.write_fmt(args).and_then(|()| stdout.flush()) {
        if e.kind() != std::io::ErrorKind::BrokenPipe {
            eprintln!("lamboot-reader: write to stdout: {e}");
            std::process::exit(1);
        }
        std::process::exit(0);
    }
}

/// The answer is still printed, so a script sees a usable result, and the
/// warning goes to stderr where it can't be mistaken for part of that result.
fn warn(message: &str) {
    eprintln!("lamboot-reader: warning: {message}");
}

fn warn_about_unsupported(cfg: &GrubCfg) {
    for construct in &cfg.unsupported {
        warn(&format!(
            "unsupported construct: {} (grub.cfg line {})",
            construct.message, construct.line
        ));
    }
}

fn warn_if_stale_default(cfg: &GrubCfg, default_grub: &DefaultGrub) {
    if let Some(in_cfg) = stale_cfg_default(cfg, default_grub) {
        warn(&format!(
            "grub.cfg sets default=\"{in_cfg}\" but /etc/default/grub has GRUB_DEFAULT=\"{}\"; GRUB follows grub.cfg, and this answer is for /etc/default/grub, which is what the next update-grub writes",
            default_grub.default.trim()
        ));
    }
}

fn warn_if_unmatched(resolved: &lamboot_reader::ResolvedDefault) {
    if let Some(selector) = &resolved.unmatched {
        warn(&format!(
            "{selector}; GRUB boots the first item of the menu level it was searching"
        ));
    }
}

/// A host without a grubenv (a new install, or Fedora and openSUSE, which keep
/// it in /boot/grub2) has no saved or one-shot entry, so a numeric or id
/// default doesn't need the file. `GRUB_DEFAULT=saved` does.
fn read_grubenv_for_resolving(
    path: &std::path::Path,
    default_grub: &DefaultGrub,
) -> Result<GrubEnv, Box<dyn std::error::Error>> {
    match parse_grubenv(path) {
        Err(GrubEnvError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            if default_grub.default.trim() == "saved" {
                return Err(format!(
                    "grubenv not found at {}, and GRUB_DEFAULT=saved reads saved_entry from it (use --grubenv if it lives elsewhere, as it does under /boot/grub2 on Fedora and openSUSE)",
                    path.display()
                )
                .into());
            }
            Ok(GrubEnv::default())
        }
        other => Ok(other?),
    }
}

macro_rules! outln {
    ($($arg:tt)*) => { write_stdout(format_args!("{}\n", format_args!($($arg)*))) };
}

fn main() -> ExitCode {
    // clap exits 2 for a usage error, which would read as drift in a script
    // that checks `compare-cmdline`'s status.
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            return ExitCode::from(u8::from(e.use_stderr()));
        }
    };
    match run(cli) {
        Ok(code) => code,
        Err(e) => {
            // Treat BrokenPipe specially so piping to `head` exits 0
            // instead of writing an error. Same idiom std uses for
            // built-in utilities.
            if let Some(io_err) = e.downcast_ref::<std::io::Error>() {
                if io_err.kind() == std::io::ErrorKind::BrokenPipe {
                    return ExitCode::from(0);
                }
            }
            eprintln!("lamboot-reader: {e}");
            ExitCode::from(1)
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode, Box<dyn std::error::Error>> {
    match cli.cmd {
        Cmd::ListKernels => {
            let cfg = parse_grub_cfg(&cli.grub_cfg)?;
            warn_about_unsupported(&cfg);
            if cli.json {
                outln!("{}", serde_json::to_string_pretty(&cfg.entries)?);
            } else {
                for e in &cfg.entries {
                    let recovery = if e.is_recovery() { " [recovery]" } else { "" };
                    let version = e.kernel_version().unwrap_or("?");
                    let kind = format!("{:?}", e.kind);
                    outln!(
                        "{kind:<8} {ver:<20} {id}{rec}",
                        kind = kind,
                        ver = version,
                        id = e.id.as_deref().unwrap_or("(no-id)"),
                        rec = recovery,
                    );
                }
            }
            Ok(ExitCode::from(0))
        }
        Cmd::Default => {
            let cfg = parse_grub_cfg(&cli.grub_cfg)?;
            let dg = parse_default_grub(&cli.default_grub)?;
            warn_about_unsupported(&cfg);
            warn_if_stale_default(&cfg, &dg);
            let env = read_grubenv_for_resolving(&cli.grubenv, &dg)?;
            let r = resolve_default(&cfg, &env, &dg)?;
            warn_if_unmatched(&r);
            if cli.json {
                outln!("{}", serde_json::to_string_pretty(&r)?);
            } else {
                outln!("reason: {:?}", r.reason);
                if let Some(selector) = &r.unmatched {
                    outln!("unmatched: {selector}");
                }
                outln!("title:  {}", r.entry.title);
                outln!("id:     {}", r.entry.id.as_deref().unwrap_or("(none)"));
                outln!("kernel: {}", r.entry.kernel.as_deref().unwrap_or("(none)"));
                outln!("cmdline: {}", r.entry.cmdline);
            }
            Ok(ExitCode::from(0))
        }
        Cmd::Cmdline { kernel } => {
            let cfg = parse_grub_cfg(&cli.grub_cfg)?;
            warn_about_unsupported(&cfg);
            let entry = if let Some(v) = kernel.as_deref() {
                cfg.entry_by_kernel_version(v)
                    .ok_or_else(|| format!("no menuentry for kernel version {v:?}"))?
                    .clone()
            } else {
                let dg = parse_default_grub(&cli.default_grub)?;
                warn_if_stale_default(&cfg, &dg);
                let env = read_grubenv_for_resolving(&cli.grubenv, &dg)?;
                let resolved = resolve_default(&cfg, &env, &dg)?;
                warn_if_unmatched(&resolved);
                resolved.entry
            };
            if cli.json {
                #[derive(serde::Serialize)]
                struct Out<'a> {
                    cmdline: &'a str,
                    kernel: Option<&'a str>,
                    initrd: Option<&'a str>,
                }
                outln!(
                    "{}",
                    serde_json::to_string_pretty(&Out {
                        cmdline: &entry.cmdline,
                        kernel: entry.kernel.as_deref(),
                        initrd: entry.initrd.as_deref(),
                    })?
                );
            } else {
                outln!("{}", entry.cmdline);
            }
            Ok(ExitCode::from(0))
        }
        Cmd::CompareCmdline => {
            let cfg = parse_grub_cfg(&cli.grub_cfg)?;
            let dg = parse_default_grub(&cli.default_grub)?;
            warn_about_unsupported(&cfg);
            warn_if_stale_default(&cfg, &dg);
            let env = read_grubenv_for_resolving(&cli.grubenv, &dg)?;
            let r = resolve_default(&cfg, &env, &dg)?;
            warn_if_unmatched(&r);
            let drift = compare_cmdline(&r.entry, &dg);
            if cli.json {
                outln!("{}", serde_json::to_string_pretty(&drift)?);
            } else if drift.matches {
                outln!("ok: cmdline matches /etc/default/grub for default entry");
            } else {
                outln!("drift detected for default entry ({}):", r.entry.title);
                outln!("  effective: {}", drift.effective);
                outln!("  expected:  {}", drift.expected);
                if !drift.extra_in_effective.is_empty() {
                    outln!(
                        "  extra in effective: {}",
                        drift.extra_in_effective.join(" ")
                    );
                }
                if !drift.missing_from_effective.is_empty() {
                    outln!(
                        "  missing from effective: {}",
                        drift.missing_from_effective.join(" ")
                    );
                }
            }
            Ok(if drift.matches {
                ExitCode::from(0)
            } else {
                ExitCode::from(2)
            })
        }
        Cmd::ParseDefaultGrub => {
            let dg = parse_default_grub(&cli.default_grub)?;
            if cli.json {
                outln!("{}", serde_json::to_string_pretty(&dg)?);
            } else {
                outln!("GRUB_DEFAULT={}", dg.default);
                outln!("GRUB_TIMEOUT={}", dg.timeout);
                outln!("GRUB_TIMEOUT_STYLE={}", dg.timeout_style);
                outln!("GRUB_CMDLINE_LINUX_DEFAULT={}", dg.cmdline_linux_default);
                outln!("GRUB_CMDLINE_LINUX={}", dg.cmdline_linux);
                outln!("full_cmdline={}", dg.full_cmdline());
                outln!("recovery_cmdline={}", dg.recovery_cmdline());
            }
            Ok(ExitCode::from(0))
        }
        Cmd::Grubenv => {
            let env = parse_grubenv(&cli.grubenv)?;
            if cli.json {
                outln!("{}", serde_json::to_string_pretty(&env)?);
            } else {
                outln!(
                    "saved_entry={}",
                    env.saved_entry.as_deref().unwrap_or("(unset)")
                );
                outln!(
                    "next_entry={}",
                    env.next_entry.as_deref().unwrap_or("(unset)")
                );
                outln!(
                    "recordfail={}",
                    env.recordfail.as_deref().unwrap_or("(unset)")
                );
                for (k, v) in &env.raw {
                    if !matches!(k.as_str(), "saved_entry" | "next_entry" | "recordfail") {
                        outln!("{k}={v}");
                    }
                }
            }
            Ok(ExitCode::from(0))
        }
    }
}
