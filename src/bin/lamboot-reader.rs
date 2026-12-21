//! `lamboot-reader` - CLI front-end for the `lamboot-reader`
//! library. Consumed by `lamboot-pve-host-install`, the
//! `/etc/kernel/postinst.d/zz-lamboot` hook, and the `cmdline-sync`
//! helper. Also useful for hand diagnostics.
//!
//! Every subcommand supports `--json` for machine-readable output.
//! Exit codes:
//!
//! * `0` - success
//! * `1` - input error (file missing, parse failure, etc.)
//! * `2` - operation found a drift / mismatch (for `compare-cmdline`)
//! * `3` - internal error

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use lamboot_reader::{
    CRATE_VERSION, compare_cmdline, parse_default_grub, parse_grub_cfg, parse_grubenv,
    resolve_default,
};

#[derive(Parser, Debug)]
#[command(
    name = "lamboot-reader",
    version = CRATE_VERSION,
    about = "Parse and reason about GRUB configuration files (grub.cfg, /etc/default/grub, grubenv). Used by lamboot-pve-host-install and the zz-lamboot kernel postinst hook to detect cmdline drift and pick the right kernel for a BLS entry.",
    propagate_version = true,
)]
struct Cli {
    /// Path to grub.cfg. Defaults to /boot/grub/grub.cfg.
    #[arg(long, global = true, default_value = "/boot/grub/grub.cfg")]
    grub_cfg: PathBuf,

    /// Path to /etc/default/grub.
    #[arg(long, global = true, default_value = "/etc/default/grub")]
    default_grub: PathBuf,

    /// Path to grubenv. Defaults to /boot/grub/grubenv.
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
    /// List every menuentry in grub.cfg.
    ListKernels,

    /// Print the menuentry GRUB would boot right now.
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

    /// Print grubenv as JSON.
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

macro_rules! outln {
    ($($arg:tt)*) => { write_stdout(format_args!("{}\n", format_args!($($arg)*))) };
}

fn main() -> ExitCode {
    let cli = Cli::parse();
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
            let env = parse_grubenv(&cli.grubenv)?;
            let dg = parse_default_grub(&cli.default_grub)?;
            let r = resolve_default(&cfg, &env, &dg)?;
            if cli.json {
                outln!("{}", serde_json::to_string_pretty(&r)?);
            } else {
                outln!("reason: {:?}", r.reason);
                outln!("title:  {}", r.entry.title);
                outln!("id:     {}", r.entry.id.as_deref().unwrap_or("(none)"));
                outln!("kernel: {}", r.entry.kernel.as_deref().unwrap_or("(none)"));
                outln!("cmdline: {}", r.entry.cmdline);
            }
            Ok(ExitCode::from(0))
        }
        Cmd::Cmdline { kernel } => {
            let cfg = parse_grub_cfg(&cli.grub_cfg)?;
            let entry = if let Some(v) = kernel.as_deref() {
                cfg.entry_by_kernel_version(v)
                    .ok_or_else(|| format!("no menuentry for kernel version {v:?}"))?
                    .clone()
            } else {
                let env = parse_grubenv(&cli.grubenv)?;
                let dg = parse_default_grub(&cli.default_grub)?;
                resolve_default(&cfg, &env, &dg)?.entry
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
            let env = parse_grubenv(&cli.grubenv)?;
            let dg = parse_default_grub(&cli.default_grub)?;
            let r = resolve_default(&cfg, &env, &dg)?;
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
