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

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use lamboot_reader::{
    CRATE_VERSION, DefaultGrub, GrubCfg, GrubEnv, GrubEnvError, ResolveError, ResolvedDefault,
    compare_cmdline, parse_default_grub, parse_grub_cfg, parse_grubenv, resolve_default,
    stale_cfg_default,
};

#[derive(Parser, Debug)]
#[command(
    name = "lamboot-reader",
    version = CRATE_VERSION,
    about = "Parse and reason about GRUB configuration files (grub.cfg, /etc/default/grub, grubenv). Read-only. It answers which entry GRUB would boot and whether its kernel command line has drifted from /etc/default/grub.",
    propagate_version = true,
    after_help = "It reads grub.cfg without running it. `if` blocks, `function`, `source` and `blscfg` aren't evaluated, and the tool prints \"unsupported construct\" on stderr where it can tell that matters. A `set default=` in grub.cfg isn't used either, so answers follow /etc/default/grub and grubenv, and a warning says when grub.cfg's own default disagrees. See the README for the list.\n\nWhere blscfg holds the entries and the answer can't be known, list-kernels, default, cmdline and compare-cmdline exit 1 with a message starting [blscfg-unread].\n\nWithout --grub-cfg it reads /boot/grub/grub.cfg, or /boot/grub2/grub.cfg when the first isn't there (Fedora, RHEL, openSUSE).\n\nExit status: 0 on success (for compare-cmdline, no drift), 1 on any error including a command-line usage error, 2 when compare-cmdline finds drift.",
)]
struct Cli {
    /// Path to grub.cfg. Without it, /boot/grub/grub.cfg is read, or
    /// /boot/grub2/grub.cfg when the first isn't there.
    #[arg(long, global = true)]
    grub_cfg: Option<PathBuf>,

    /// Path to /etc/default/grub.
    #[arg(long, global = true, default_value = "/etc/default/grub")]
    default_grub: PathBuf,

    /// Path to grubenv. Without it, the grubenv beside the grub.cfg that was
    /// found is read; with --grub-cfg, or when no grub.cfg is found, it's
    /// /boot/grub/grubenv, then /boot/grub2/grubenv. A missing file counts as
    /// empty, except for the `grubenv` command and for GRUB_DEFAULT=saved.
    #[arg(long, global = true)]
    grubenv: Option<PathBuf>,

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

/// Where distributions keep GRUB's files, in the order they're tried: Debian,
/// Ubuntu, Arch and Proxmox use the first, Fedora, RHEL and openSUSE the second.
const GRUB_DIRS: [&str; 2] = ["boot/grub", "boot/grub2"];

/// Only "not found" rules a path out. A file behind a directory the user can't
/// search (Fedora's /boot/grub2) is chosen, so the read reports the real error.
fn is_present(path: &Path) -> bool {
    !matches!(path.metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

fn either(paths: &[PathBuf]) -> String {
    let shown: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    shown.join(" or ")
}

/// `root` is `/` outside the tests.
fn locate_grub_cfg(root: &Path, given: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = given {
        return Ok(path.to_path_buf());
    }
    let tried: Vec<PathBuf> = GRUB_DIRS
        .iter()
        .map(|dir| root.join(dir).join("grub.cfg"))
        .collect();
    tried
        .iter()
        .find(|path| is_present(path))
        .cloned()
        .ok_or_else(|| {
            format!(
                "could not find grub.cfg at {}; name the file with --grub-cfg",
                either(&tried)
            )
        })
}

struct GrubEnvFile {
    path: PathBuf,
    /// Every path looked at, for the message when the file isn't there.
    looked_at: String,
}

/// GRUB reads the grubenv beside its grub.cfg, so a grub.cfg found by the
/// search decides the directory. A named grub.cfg may be a copy kept anywhere,
/// so it doesn't.
fn locate_grubenv(root: &Path, given: Option<&Path>, given_cfg: Option<&Path>) -> GrubEnvFile {
    let beside_found_cfg = || match given_cfg {
        Some(_) => None,
        None => locate_grub_cfg(root, None).ok(),
    };
    let candidates: Vec<PathBuf> = if let Some(path) = given {
        vec![path.to_path_buf()]
    } else if let Some(cfg) = beside_found_cfg() {
        vec![cfg.with_file_name("grubenv")]
    } else {
        GRUB_DIRS
            .iter()
            .map(|dir| root.join(dir).join("grubenv"))
            .collect()
    };
    match candidates.iter().find(|path| is_present(path)) {
        Some(path) => GrubEnvFile {
            looked_at: path.display().to_string(),
            path: path.clone(),
        },
        None => GrubEnvFile {
            looked_at: either(&candidates),
            path: candidates[0].clone(),
        },
    }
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
    file: &GrubEnvFile,
    default_grub: &DefaultGrub,
) -> Result<GrubEnv, Box<dyn std::error::Error>> {
    match parse_grubenv(&file.path) {
        Err(GrubEnvError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            if default_grub.default.trim() == "saved" {
                return Err(format!(
                    "grubenv not found at {}, and GRUB_DEFAULT=saved reads saved_entry from it (use --grubenv if it lives elsewhere)",
                    file.looked_at
                )
                .into());
            }
            Ok(GrubEnv::default())
        }
        other => Ok(other?),
    }
}

/// With every Linux entry behind `blscfg`, what the file spells out is at most
/// the firmware item: not a list of kernels, and not what GRUB boots. Checked
/// before the other files are read, so their errors don't stand in for this one.
fn refuse_unread_entries(cfg: &GrubCfg) -> Result<(), ResolveError> {
    if cfg.blscfg_line().is_some() && cfg.entries.iter().all(|entry| entry.kernel.is_none()) {
        return Err(ResolveError::BlscfgUnread);
    }
    Ok(())
}

/// The entry GRUB would boot, with the warnings that qualify it. A refusal
/// prints none, so its message is the first line on stderr.
fn resolve_with_warnings(
    cfg: &GrubCfg,
    env: &GrubEnv,
    default_grub: &DefaultGrub,
) -> Result<ResolvedDefault, ResolveError> {
    let resolved = resolve_default(cfg, env, default_grub);
    if !matches!(resolved, Err(ResolveError::BlscfgUnread)) {
        warn_about_unsupported(cfg);
        warn_if_stale_default(cfg, default_grub);
    }
    let resolved = resolved?;
    warn_if_unmatched(&resolved);
    Ok(resolved)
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
    match run(&cli, Path::new("/")) {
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

fn run(cli: &Cli, root: &Path) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let grub_cfg = || locate_grub_cfg(root, cli.grub_cfg.as_deref());
    let grubenv = || locate_grubenv(root, cli.grubenv.as_deref(), cli.grub_cfg.as_deref());
    match &cli.cmd {
        Cmd::ListKernels => {
            let cfg = parse_grub_cfg(&grub_cfg()?)?;
            refuse_unread_entries(&cfg)?;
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
            let cfg = parse_grub_cfg(&grub_cfg()?)?;
            refuse_unread_entries(&cfg)?;
            let dg = parse_default_grub(&cli.default_grub)?;
            let env = read_grubenv_for_resolving(&grubenv(), &dg)?;
            let r = resolve_with_warnings(&cfg, &env, &dg)?;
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
            let cfg = parse_grub_cfg(&grub_cfg()?)?;
            refuse_unread_entries(&cfg)?;
            let entry = if let Some(v) = kernel.as_deref() {
                let found = cfg.entry_by_kernel_version(v);
                if found.is_none() && cfg.blscfg_line().is_some() {
                    return Err(ResolveError::BlscfgUnread.into());
                }
                warn_about_unsupported(&cfg);
                found
                    .ok_or_else(|| format!("no menuentry for kernel version {v:?}"))?
                    .clone()
            } else {
                let dg = parse_default_grub(&cli.default_grub)?;
                let env = read_grubenv_for_resolving(&grubenv(), &dg)?;
                resolve_with_warnings(&cfg, &env, &dg)?.entry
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
            let cfg = parse_grub_cfg(&grub_cfg()?)?;
            refuse_unread_entries(&cfg)?;
            let dg = parse_default_grub(&cli.default_grub)?;
            let env = read_grubenv_for_resolving(&grubenv(), &dg)?;
            let r = resolve_with_warnings(&cfg, &env, &dg)?;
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
            let file = grubenv();
            if cli.grubenv.is_none() && !is_present(&file.path) {
                return Err(format!(
                    "could not find grubenv at {}; name the file with --grubenv",
                    file.looked_at
                )
                .into());
            }
            let env = parse_grubenv(&file.path)?;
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

#[cfg(test)]
mod tests {
    #![expect(clippy::unwrap_used)]

    use lamboot_reader::default_grub::parse_default_grub_text;

    use super::*;

    /// A copy of one distribution's `/boot` and `/etc/default/grub`.
    fn layout(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/layouts")
            .join(name)
    }

    /// A folder holding the named files, removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str, files: &[&str]) -> Self {
            let root =
                std::env::temp_dir().join(format!("lamboot-reader-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            for file in files {
                let path = root.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, "").unwrap();
            }
            Self(root)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The title GRUB would boot, going through the search as the commands do.
    fn default_title(root: &Path) -> String {
        let cfg = parse_grub_cfg(locate_grub_cfg(root, None).unwrap()).unwrap();
        let dg = parse_default_grub(root.join("etc/default/grub")).unwrap();
        let env = read_grubenv_for_resolving(&locate_grubenv(root, None, None), &dg).unwrap();
        resolve_default(&cfg, &env, &dg).unwrap().entry.title
    }

    fn outcome(root: &Path, args: &[&str]) -> Result<(), String> {
        let default_grub = root.join("etc/default/grub");
        let cli = Cli::try_parse_from(
            ["lamboot-reader", "--default-grub"]
                .into_iter()
                .chain(default_grub.to_str())
                .chain(args.iter().copied()),
        )
        .unwrap();
        run(&cli, root).map(drop).map_err(|e| e.to_string())
    }

    #[test]
    fn fedora_and_opensuse_files_are_found_under_grub2() {
        // Each grubenv saves the second entry, so the answer shows it was read.
        for (name, title) in [
            ("fedora", "Fedora Linux (6.17.1-300.fc43.x86_64)"),
            (
                "opensuse",
                "openSUSE Leap 16.0, with Linux 6.12.0-160000.5-default",
            ),
        ] {
            let root = layout(name);
            assert_eq!(
                locate_grub_cfg(&root, None).unwrap(),
                root.join("boot/grub2/grub.cfg")
            );
            assert_eq!(
                locate_grubenv(&root, None, None).path,
                root.join("boot/grub2/grubenv")
            );
            assert_eq!(default_title(&root), title, "{name}");
            for command in [
                "list-kernels",
                "default",
                "cmdline",
                "compare-cmdline",
                "grubenv",
            ] {
                assert_eq!(outcome(&root, &[command]), Ok(()), "{name} {command}");
            }
        }
    }

    #[test]
    fn boot_grub_comes_before_boot_grub2() {
        let root = Scratch::new(
            "order",
            &[
                "boot/grub/grub.cfg",
                "boot/grub/grubenv",
                "boot/grub2/grub.cfg",
                "boot/grub2/grubenv",
            ],
        );
        let root = root.path();
        assert_eq!(
            locate_grub_cfg(root, None).unwrap(),
            root.join("boot/grub/grub.cfg")
        );
        assert_eq!(
            locate_grubenv(root, None, None).path,
            root.join("boot/grub/grubenv")
        );
    }

    #[test]
    fn grubenv_is_the_one_beside_the_grub_cfg_that_was_found() {
        let root = Scratch::new("beside", &["boot/grub2/grub.cfg", "boot/grub/grubenv"]);
        let file = locate_grubenv(root.path(), None, None);
        assert_eq!(file.path, root.path().join("boot/grub2/grubenv"));
        assert!(!file.path.exists());
    }

    #[test]
    fn a_named_grub_cfg_or_grubenv_wins_over_the_search() {
        let root = layout("fedora");
        let named = Path::new("/elsewhere/grub.cfg");
        assert_eq!(locate_grub_cfg(&root, Some(named)).unwrap(), named);
        let env = Path::new("/elsewhere/grubenv");
        assert_eq!(locate_grubenv(&root, Some(env), None).path, env);
        // A named grub.cfg doesn't move the grubenv search.
        assert_eq!(
            locate_grubenv(&root, None, Some(named)).path,
            root.join("boot/grub2/grubenv")
        );
        let both = Scratch::new("named", &["boot/grub/grubenv", "boot/grub2/grubenv"]);
        assert_eq!(
            locate_grubenv(both.path(), None, Some(named)).path,
            both.path().join("boot/grub/grubenv")
        );
        assert_eq!(
            outcome(&root, &["--grub-cfg", "/elsewhere/grub.cfg", "list-kernels"]),
            Err("could not read grub.cfg at /elsewhere/grub.cfg: No such file or directory (os error 2)".to_string())
        );
    }

    #[test]
    fn nothing_found_names_both_places_and_the_option() {
        let root = Scratch::new("nothing", &["etc/default/grub"]);
        let at = |file: &str| root.path().join(file).display().to_string();
        for command in ["list-kernels", "default", "cmdline", "compare-cmdline"] {
            assert_eq!(
                outcome(root.path(), &[command]),
                Err(format!(
                    "could not find grub.cfg at {} or {}; name the file with --grub-cfg",
                    at("boot/grub/grub.cfg"),
                    at("boot/grub2/grub.cfg")
                )),
                "{command}"
            );
        }
        assert_eq!(
            outcome(root.path(), &["grubenv"]),
            Err(format!(
                "could not find grubenv at {} or {}; name the file with --grubenv",
                at("boot/grub/grubenv"),
                at("boot/grub2/grubenv")
            ))
        );
    }

    #[test]
    fn a_saved_default_without_grubenv_says_where_it_looked() {
        let root = Scratch::new("saved", &["boot/grub2/grub.cfg"]);
        let dg = parse_default_grub_text("GRUB_DEFAULT=saved\n").unwrap();
        let error = read_grubenv_for_resolving(&locate_grubenv(root.path(), None, None), &dg)
            .unwrap_err()
            .to_string();
        let looked = root.path().join("boot/grub2/grubenv").display().to_string();
        assert!(
            error.contains(&looked) && error.contains("--grubenv"),
            "{error}"
        );
    }
}
