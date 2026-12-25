//! Behavior of the parser and resolver on realistic input, through the public API.

#![expect(clippy::unwrap_used)]

use lamboot_reader::default_grub::{parse_default_grub, parse_default_grub_text};
use lamboot_reader::grubenv::parse_grubenv_text;
use lamboot_reader::parser::parse_grub_cfg_text;
use lamboot_reader::resolver::ResolveReason;
use lamboot_reader::{DefaultGrub, ResolveError, compare_cmdline, resolve_default};

/// A normal entry, a submenu holding two kernels, then the firmware entry,
/// as grub-mkconfig lays out a Debian host.
const MENU: &str = "
menuentry 'Debian' --id debian { linux /vmlinuz-6.12 root=/dev/sda1 quiet }
submenu 'Advanced options' --id advanced {
    menuentry 'Debian, 6.12' --id adv-612 { linux /vmlinuz-6.12 root=/dev/sda1 }
    menuentry 'Debian, 6.1' --id adv-61 { linux /vmlinuz-6.1 root=/dev/sda1 }
}
menuentry 'UEFI Firmware Settings' --id uefi-firmware { fwsetup }
";

/// A host's three files in a scratch folder, run through the real binary.
struct Host {
    dir: std::path::PathBuf,
}

impl Host {
    fn new(name: &str, cfg: &str, default_grub: &str, grubenv: Option<&str>) -> Self {
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("grub.cfg"), cfg).unwrap();
        std::fs::write(dir.join("default-grub"), default_grub).unwrap();
        if let Some(env) = grubenv {
            std::fs::write(
                dir.join("grubenv"),
                format!("# GRUB Environment Block\n{env}\n"),
            )
            .unwrap();
        }
        Self { dir }
    }

    fn run(&self, args: &[&str]) -> std::process::Output {
        let path = |name: &str| self.dir.join(name).display().to_string();
        std::process::Command::new(env!("CARGO_BIN_EXE_lamboot-reader"))
            .args(["--grub-cfg", &path("grub.cfg")])
            .args(["--default-grub", &path("default-grub")])
            .args(["--grubenv", &path("grubenv")])
            .args(args)
            .output()
            .unwrap()
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn resolve(
    menu: &str,
    default: &str,
    saved: &str,
) -> Result<lamboot_reader::ResolvedDefault, ResolveError> {
    let cfg = parse_grub_cfg_text(menu).unwrap();
    let env = parse_grubenv_text(&format!("# GRUB Environment Block\n{saved}\n")).unwrap();
    let dg = DefaultGrub {
        default: default.to_string(),
        ..DefaultGrub::default()
    };
    resolve_default(&cfg, &env, &dg)
}

#[test]
fn non_ascii_titles_and_arguments_survive() {
    let cfg = parse_grub_cfg_text(
        "menuentry 'Options avancées' --class gnu-linux {\n  linux /vmlinuz-6.1 root=/dev/sda1 title=é\n}\n",
    )
    .unwrap();
    assert_eq!(cfg.entries[0].title, "Options avancées");
    assert!(
        cfg.entries[0].cmdline.contains("title=é"),
        "{}",
        cfg.entries[0].cmdline
    );
}

#[test]
fn a_braced_variable_on_a_linux_line_does_not_break_the_file() {
    let cfg = parse_grub_cfg_text(
        "menuentry 'ISO' {\n  linux /vmlinuz iso-scan/filename=${isofile} quiet\n  initrd /initrd\n}\nmenuentry 'Next' {\n  linux /vmlinuz-2\n}\n",
    )
    .unwrap();
    assert_eq!(cfg.entries.len(), 2);
    assert_eq!(cfg.entries[0].cmdline, "iso-scan/filename=${isofile} quiet");
    assert_eq!(cfg.entries[0].initrd.as_deref(), Some("/initrd"));
}

#[test]
fn a_hash_inside_a_word_is_not_a_comment() {
    let cfg =
        parse_grub_cfg_text("menuentry 'A' {\n  linux /vmlinuz a#b c # real comment\n}\n").unwrap();
    assert_eq!(cfg.entries[0].cmdline, "a#b c");
}

#[test]
fn the_id_option_given_literally_names_the_entry() {
    let cfg =
        parse_grub_cfg_text("menuentry 'T' --class linux --id my-id {\n  linux /v\n}\n").unwrap();
    assert_eq!(cfg.entries[0].id.as_deref(), Some("my-id"));
}

#[test]
fn a_numeric_default_counts_a_submenu_as_one_item() {
    let r = resolve(MENU, "2", "").unwrap();
    assert_eq!(r.entry.title, "UEFI Firmware Settings");
    assert_eq!(r.reason, ResolveReason::NumericIndex);
}

#[test]
fn a_numeric_default_past_the_last_item_boots_the_first_item() {
    // GRUB falls back to item 0 for a number past the end (measured with grub-emu 2.12).
    let r = resolve(MENU, "3", "").unwrap();
    assert_eq!(r.entry.title, "Debian");
    assert_eq!(r.reason, ResolveReason::Fallback);
}

#[test]
fn a_numeric_default_naming_a_submenu_is_not_an_entry() {
    let err = resolve(MENU, "1", "").unwrap_err();
    assert!(matches!(err, ResolveError::SelectsSubmenu { .. }), "{err}");
}

#[test]
fn a_saved_entry_inside_a_submenu_resolves() {
    // Choosing an older kernel under "Advanced options" with GRUB_SAVEDEFAULT=true
    // stores the submenu id and the entry id, joined with `>`.
    let r = resolve(MENU, "saved", "saved_entry=advanced>adv-61").unwrap();
    assert_eq!(r.entry.title, "Debian, 6.1");
    assert_eq!(r.reason, ResolveReason::SavedEntry);
}

#[test]
fn a_one_shot_entry_inside_a_submenu_resolves() {
    let r = resolve(MENU, "0", "next_entry=advanced>adv-612").unwrap();
    assert_eq!(r.entry.title, "Debian, 6.12");
    assert_eq!(r.reason, ResolveReason::NextEntry);
}

#[test]
fn a_numeric_path_names_an_entry_inside_a_submenu() {
    let r = resolve(MENU, "1>1", "").unwrap();
    assert_eq!(r.entry.title, "Debian, 6.1");
    assert_eq!(r.reason, ResolveReason::NumericIndex);
}

#[test]
fn a_title_path_names_an_entry() {
    let r = resolve(MENU, "Advanced options>Debian, 6.1", "").unwrap();
    assert_eq!(r.entry.title, "Debian, 6.1");
    assert_eq!(r.reason, ResolveReason::LiteralId);
    assert_eq!(
        resolve(MENU, "UEFI Firmware Settings", "")
            .unwrap()
            .entry
            .id
            .as_deref(),
        Some("uefi-firmware")
    );
}

#[test]
fn a_backslash_escapes_a_greater_than_sign_in_a_title() {
    let menu = "menuentry 'A>B' --id ab { linux /v }\nmenuentry 'C' --id c { linux /v }\n";
    assert_eq!(
        resolve(menu, "A\\>B", "").unwrap().entry.id.as_deref(),
        Some("ab")
    );
}

#[test]
fn a_bare_id_that_lives_only_inside_a_submenu_boots_the_first_item() {
    // GRUB looks for a lone id among the items of the top menu only, so an id
    // that exists inside a submenu matches nothing there.
    let r = resolve(MENU, "adv-61", "").unwrap();
    assert_eq!(r.entry.title, "Debian");
    assert_eq!(r.reason, ResolveReason::Fallback);
    let r = resolve(MENU, "0", "saved_entry=adv-61").unwrap();
    assert_eq!(r.entry.title, "Debian");
}

#[test]
fn a_selector_that_matches_nothing_boots_the_first_item() {
    for default in ["no-such-entry", "No Such Title"] {
        let r = resolve(MENU, default, "").unwrap();
        assert_eq!(r.entry.title, "Debian", "{default}");
        assert_eq!(r.reason, ResolveReason::Fallback, "{default}");
    }
    // A removed kernel's saved id, an empty saved id and a stale one-shot id.
    for saved in ["saved_entry=gone-kernel", "saved_entry="] {
        let r = resolve(MENU, "saved", saved).unwrap();
        assert_eq!(r.entry.title, "Debian", "{saved}");
        assert_eq!(r.reason, ResolveReason::Fallback, "{saved}");
    }
    let r = resolve(MENU, "2", "next_entry=gone-kernel").unwrap();
    assert_eq!(r.entry.title, "Debian");
    assert_eq!(r.reason, ResolveReason::Fallback);
    // A saved path whose kernel was removed lands on its submenu's first entry.
    let r = resolve(MENU, "saved", "saved_entry=advanced>gone-kernel").unwrap();
    assert_eq!(r.entry.title, "Debian, 6.12");
    assert_eq!(r.reason, ResolveReason::Fallback);
}

#[test]
fn a_path_that_stops_matching_inside_a_submenu_boots_that_submenus_first_item() {
    // `1>6` on a stock Debian file: GRUB boots the submenu's first entry.
    for default in ["advanced>nope", "1>9"] {
        let r = resolve(MENU, default, "").unwrap();
        assert_eq!(r.entry.title, "Debian, 6.12", "{default}");
        assert_eq!(r.reason, ResolveReason::Fallback, "{default}");
    }
}

#[test]
fn a_fallback_to_a_submenu_is_still_a_submenu_error() {
    let menu = "submenu 'S' --id s { menuentry 'In' --id in { linux /v } }
menuentry 'B' --id b { linux /v }
";
    let err = resolve(menu, "gone", "").unwrap_err();
    assert!(matches!(err, ResolveError::SelectsSubmenu { .. }), "{err}");
}

#[test]
fn a_path_through_a_plain_entry_is_still_an_error() {
    assert!(matches!(
        resolve(MENU, "0>0", "").unwrap_err(),
        ResolveError::NotFound { .. }
    ));
}

#[test]
fn a_default_that_names_a_submenu_is_an_error_that_says_what_grub_does() {
    for default in ["advanced", "1", "Advanced options"] {
        let err = resolve(MENU, default, "").unwrap_err();
        assert!(matches!(err, ResolveError::SelectsSubmenu { .. }), "{err}");
        let text = err.to_string();
        assert!(text.contains("opens"), "{text}");
        assert!(text.contains("GRUB_DEFAULT"), "{text}");
    }
    let err = resolve(MENU, "saved", "saved_entry=advanced").unwrap_err();
    assert!(err.to_string().contains("saved_entry"), "{err}");
    let err = resolve(MENU, "0", "next_entry=advanced").unwrap_err();
    assert!(err.to_string().contains("next_entry"), "{err}");
}

#[test]
fn a_grub_variable_on_an_entry_is_not_drift() {
    // Ubuntu entries end in $vt_handoff, which GRUB expands at boot.
    let cfg = parse_grub_cfg_text(
        "menuentry 'Ubuntu' { linux /vmlinuz root=/dev/sda1 ro quiet splash $vt_handoff }\n",
    )
    .unwrap();
    let dg = parse_default_grub_text("GRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash\"\n").unwrap();
    let drift = compare_cmdline(&cfg.entries[0], &dg);
    assert!(drift.matches, "{:?}", drift.extra_in_effective);
}

#[test]
fn a_comment_after_a_default_grub_value_is_not_part_of_it() {
    let dg = parse_default_grub_text(
        "GRUB_TIMEOUT=\"5\" # seconds\nGRUB_DEFAULT=0 # first\nGRUB_CMDLINE_LINUX=\"a # b\"\n",
    )
    .unwrap();
    assert_eq!(dg.timeout, "5");
    assert_eq!(dg.default, "0");
    assert_eq!(dg.cmdline_linux, "a # b");
}

#[test]
fn an_earlier_assignment_is_expanded_in_a_later_one() {
    let dg = parse_default_grub_text(
        "GRUB_CMDLINE_LINUX=\"a b\"\nGRUB_CMDLINE_LINUX=\"$GRUB_CMDLINE_LINUX boot=zfs\"\nGRUB_CMDLINE_LINUX_DEFAULT=\"\\$HOME ${UNSET}\"\n",
    )
    .unwrap();
    assert_eq!(dg.cmdline_linux, "a b boot=zfs");
    assert_eq!(dg.cmdline_linux_default, "$HOME ${UNSET}");
}

#[test]
fn the_grub_d_directory_is_read_in_name_order() {
    let base = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("grub-d-test");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("grub.d")).unwrap();
    std::fs::write(
        base.join("grub"),
        "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet\"\nGRUB_TIMEOUT=5\n",
    )
    .unwrap();
    std::fs::write(
        base.join("grub.d/50-zfs.cfg"),
        "GRUB_CMDLINE_LINUX_DEFAULT=\"$GRUB_CMDLINE_LINUX_DEFAULT root=ZFS\"\n",
    )
    .unwrap();
    std::fs::write(base.join("grub.d/10-timeout.cfg"), "GRUB_TIMEOUT=1\n").unwrap();
    std::fs::write(base.join("grub.d/README"), "GRUB_TIMEOUT=99\n").unwrap();
    let dg = parse_default_grub(base.join("grub")).unwrap();
    assert_eq!(dg.cmdline_linux_default, "quiet root=ZFS");
    assert_eq!(dg.timeout, "1");
}

#[test]
fn deeply_nested_submenus_are_an_error_not_a_stack_overflow() {
    let text = "submenu 'x' {\n".repeat(200_000);
    let err = parse_grub_cfg_text(&text).unwrap_err();
    assert!(
        matches!(err, lamboot_reader::GrubCfgError::Unsupported { .. }),
        "{err}"
    );
}

#[test]
fn a_closed_stdout_is_not_a_panic() {
    // A pipe with no reader fails every write with EPIPE, as `| head` does.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pve2-grub.cfg");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_lamboot-reader"))
        .args(["--grub-cfg", fixture, "list-kernels"])
        .stdout(writer)
        .stderr(std::process::Stdio::piped())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert_ne!(out.status.code(), Some(101), "{stderr}");
}

#[test]
fn the_help_and_manual_do_not_claim_lamboot_uses_the_tool() {
    let help = std::process::Command::new(env!("CARGO_BIN_EXE_lamboot-reader"))
        .arg("--help")
        .output()
        .unwrap();
    let help = String::from_utf8_lossy(&help.stdout);
    let manual = include_str!("../man/lamboot-reader.1");
    for claim in [
        "zz-lamboot",
        "lamboot-pve-host-install",
        "host install and its kernel hook",
    ] {
        assert!(!help.contains(claim), "--help still says {claim}");
        assert!(!manual.contains(claim), "the manual still says {claim}");
    }
}

#[test]
fn a_selector_that_matches_nothing_is_reported_by_every_command_that_resolves() {
    let host = Host::new(
        "unmatched-default",
        MENU,
        "GRUB_DEFAULT=saved\n",
        Some("saved_entry=gone-kernel"),
    );
    let out = host.run(&["--json", "default"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["reason"], "fallback");
    assert_eq!(json["entry"]["id"], "debian");
    assert_eq!(
        json["unmatched"],
        "saved_entry=\"gone-kernel\" matched no menu item"
    );

    let out = host.run(&["default"]);
    assert!(
        text(&out.stdout).contains("unmatched: saved_entry=\"gone-kernel\" matched no menu item"),
        "{}",
        text(&out.stdout)
    );
    for command in [&["default"][..], &["cmdline"], &["compare-cmdline"]] {
        let out = host.run(command);
        let stderr = text(&out.stderr);
        assert!(
            stderr.contains("warning: saved_entry=\"gone-kernel\" matched no menu item")
                && stderr.contains("first item"),
            "{command:?}: {stderr}"
        );
    }
}

#[test]
fn a_selector_that_matches_leaves_json_and_stderr_as_they_were() {
    let host = Host::new(
        "matched-default",
        MENU,
        "GRUB_DEFAULT=0\n",
        Some("recordfail=1"),
    );
    let out = host.run(&["--json", "default"]);
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(json.get("unmatched").is_none(), "{json}");
    assert_eq!(text(&out.stderr), "");
}

#[test]
fn a_missing_grubenv_is_empty_unless_the_default_is_saved() {
    let host = Host::new("no-grubenv", MENU, "GRUB_DEFAULT=2\n", None);
    for command in [&["default"][..], &["cmdline"], &["compare-cmdline"]] {
        let out = host.run(command);
        assert_ne!(
            out.status.code(),
            Some(1),
            "{command:?}: {}",
            text(&out.stderr)
        );
        assert_eq!(text(&out.stderr), "", "{command:?}");
    }
    let out = host.run(&["--json", "default"]);
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["entry"]["title"], "UEFI Firmware Settings");
    assert_eq!(json["reason"], "numeric_index");
}

#[test]
fn a_missing_grubenv_is_an_error_when_the_default_is_saved() {
    let host = Host::new("no-grubenv-saved", MENU, "GRUB_DEFAULT=saved\n", None);
    let out = host.run(&["default"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("GRUB_DEFAULT=saved") && stderr.contains("grubenv"),
        "{stderr}"
    );
}

#[test]
fn the_grubenv_command_still_needs_the_file() {
    let host = Host::new("no-grubenv-cmd", MENU, "GRUB_DEFAULT=0\n", None);
    let out = host.run(&["grubenv"]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn an_id_given_with_an_equals_sign_names_the_entry() {
    let cfg = parse_grub_cfg_text(
        "menuentry 'T' --class=linux --id=my-id { linux /v }\nsubmenu 'S' --id=sub-id { menuentry 'In' --id=in-id { linux /v } }\n",
    )
    .unwrap();
    assert_eq!(cfg.entries[0].id.as_deref(), Some("my-id"));
    assert_eq!(cfg.entries[0].classes, ["linux"]);
    assert_eq!(cfg.entries[1].id.as_deref(), Some("in-id"));
    assert_eq!(cfg.entries[1].submenu_id.as_deref(), Some("sub-id"));
}

#[test]
fn an_option_before_the_title_does_not_become_the_title() {
    let cfg = parse_grub_cfg_text(
        "menuentry --class foo 'Title' --id first { linux /v }\n\
         menuentry --users admin --hotkey=k --unrestricted \"Second\" --id=second { linux /v }\n\
         menuentry --id third Third { linux /v }\n",
    )
    .unwrap();
    let seen: Vec<_> = cfg
        .entries
        .iter()
        .map(|e| (e.title.as_str(), e.id.as_deref()))
        .collect();
    assert_eq!(
        seen,
        [
            ("Title", Some("first")),
            ("Second", Some("second")),
            ("Third", Some("third"))
        ]
    );
    assert_eq!(cfg.entries[0].classes, ["foo"]);
}

#[test]
fn a_word_that_starts_with_a_quote_and_continues_keeps_its_tail() {
    let cfg = parse_grub_cfg_text(
        "menuentry 'It'\"'\"'s' --id its { linux /v 'quiet'splash \"a\"'b'c root=/dev/sda1 }\n",
    )
    .unwrap();
    assert_eq!(cfg.entries[0].title, "It's");
    assert_eq!(cfg.entries[0].cmdline, "quietsplash abc root=/dev/sda1");
    assert_eq!(cfg.entries[0].id.as_deref(), Some("its"));
}

/// Run the binary with a ceiling on its memory and a deadline, so a read that
/// never ends fails the test instead of hanging or exhausting the machine.
fn run_bounded(args: &[&str]) -> Option<std::process::Output> {
    let mut child = std::process::Command::new("sh")
        .args(["-c", "ulimit -v 2097152; exec \"$0\" \"$@\""])
        .arg(env!("CARGO_BIN_EXE_lamboot-reader"))
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if child.try_wait().unwrap().is_some() {
            return Some(child.wait_with_output().unwrap());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    child.kill().unwrap();
    let _ = child.wait();
    None
}

#[test]
fn a_fifo_is_refused_instead_of_blocking() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("fifo-input");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fifo = dir.join("grub.cfg");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status();
    if !made.is_ok_and(|s| s.success()) {
        return;
    }
    let out = run_bounded(&["--grub-cfg", fifo.to_str().unwrap(), "list-kernels"])
        .expect("the binary blocked on a FIFO with no writer");
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("not a regular file"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn a_device_that_never_ends_is_refused() {
    let out = run_bounded(&["--grub-cfg", "/dev/zero", "list-kernels"])
        .expect("the binary kept reading /dev/zero");
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("not a regular file"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn a_directory_is_refused_by_every_input() {
    let dir = env!("CARGO_TARGET_TMPDIR");
    for args in [
        ["--grub-cfg", dir, "list-kernels"],
        ["--default-grub", dir, "parse-default-grub"],
        ["--grubenv", dir, "grubenv"],
    ] {
        let out = run_bounded(&args).unwrap();
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(
            text(&out.stderr).contains("not a regular file"),
            "{args:?}: {}",
            text(&out.stderr)
        );
    }
}

#[test]
fn an_input_file_over_64_mib_is_refused_with_its_limit() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("huge-input");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let huge = dir.join("huge");
    // A sparse file, so the test writes no data.
    std::fs::File::create(&huge)
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    let huge = huge.to_str().unwrap();
    for args in [
        ["--grub-cfg", huge, "list-kernels"],
        ["--default-grub", huge, "parse-default-grub"],
        ["--grubenv", huge, "grubenv"],
    ] {
        let out = run_bounded(&args).unwrap();
        assert_eq!(
            out.status.code(),
            Some(1),
            "{args:?}: {}",
            text(&out.stderr)
        );
        let stderr = text(&out.stderr);
        assert!(stderr.contains("64 MiB"), "{args:?}: {stderr}");
    }
}

#[test]
fn a_usage_error_exits_1_so_that_2_only_means_drift() {
    let bin = env!("CARGO_BIN_EXE_lamboot-reader");
    for args in [
        &["bogus"][..],
        &[],
        &["--no-such-option", "default"],
        &["cmdline", "--kernel"],
    ] {
        let out = std::process::Command::new(bin).args(args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(1),
            "{args:?}: {}",
            text(&out.stderr)
        );
        assert!(!out.stderr.is_empty(), "{args:?} printed nothing");
    }
    for args in [&["--help"][..], &["--version"], &["help", "default"]] {
        let out = std::process::Command::new(bin).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert!(!out.stdout.is_empty(), "{args:?} printed nothing");
    }
}

#[test]
fn drift_still_exits_2() {
    let cfg = "menuentry 'A' --id a { linux /vmlinuz-1 root=/dev/sda1 quiet }\n";
    let host = Host::new(
        "drift-exit",
        cfg,
        "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash\"\n",
        None,
    );
    assert_eq!(host.run(&["compare-cmdline"]).status.code(), Some(2));
}

#[test]
fn nothing_claims_an_exit_code_3() {
    let help = std::process::Command::new(env!("CARGO_BIN_EXE_lamboot-reader"))
        .arg("--help")
        .output()
        .unwrap();
    let help = text(&help.stdout);
    let docs = [
        ("--help", help.as_str()),
        ("README", include_str!("../README.md")),
        ("manual", include_str!("../man/lamboot-reader.1")),
        ("binary docs", include_str!("../src/bin/lamboot-reader.rs")),
    ];
    for (place, doc) in docs {
        assert!(
            !doc.contains("internal error"),
            "{place} still says 3 is an internal error"
        );
        assert!(!doc.contains("`3`"), "{place} still lists exit code 3");
    }
    assert!(
        help.contains("Exit status"),
        "--help doesn't list the exit codes"
    );
}

fn assert_no_constructs(cfg: &str) {
    assert_eq!(constructs(cfg), Vec::<String>::new(), "{cfg}");
}

fn constructs(cfg: &str) -> Vec<String> {
    parse_grub_cfg_text(cfg)
        .unwrap()
        .unsupported
        .into_iter()
        .map(|u| format!("{}: {}", u.line, u.message))
        .collect()
}

#[test]
fn a_function_that_defines_entries_is_flagged_and_a_plain_one_is_not() {
    let flagged =
        constructs("\nfunction add_kernels {\n  menuentry 'K' { linux /v }\n}\nadd_kernels\n");
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(
        flagged[0].starts_with("2: `function` defines menu entries"),
        "{flagged:?}"
    );
    assert_no_constructs("function recordfail {\n  set recordfail=1\n}\n");
}

#[test]
fn a_source_is_flagged_except_the_custom_cfg_hook() {
    let flagged = constructs("source /boot/grub/extra.cfg\n. /boot/grub/more.cfg\n");
    assert_eq!(flagged.len(), 2, "{flagged:?}");
    assert!(flagged[0].contains("`source` of /boot/grub/extra.cfg isn't followed"));
    assert_no_constructs(
        "if [ -f ${config_directory}/custom.cfg ]; then\n  source ${config_directory}/custom.cfg\nfi\n",
    );
}

#[test]
fn entries_in_more_than_one_branch_of_an_if_are_flagged() {
    let both = "if [ \"$x\" = a ]; then\n  menuentry 'A' { linux /a }\nelse\n  menuentry 'B' { linux /b }\nfi\n";
    let flagged = constructs(both);
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(
        flagged[0].starts_with("1: `if` has menu entries in more than one branch"),
        "{flagged:?}"
    );
    // The firmware entry of a stock file sits in one branch and is left alone.
    assert_no_constructs("if [ \"$x\" = a ]; then\n  menuentry 'A' { linux /a }\nfi\n");
    assert_no_constructs(
        "if a; then\n  if b; then\n    menuentry 'A' { linux /a }\n  fi\nelse\n  echo none\nfi\n",
    );
}

#[test]
fn an_entry_on_the_same_line_as_then_is_still_an_entry() {
    let cfg = parse_grub_cfg_text("if true; then menuentry 'A' --id a { linux /a }; fi\n").unwrap();
    assert_eq!(cfg.entries.len(), 1);
    assert_eq!(cfg.menu.len(), 1);
}

#[test]
fn a_blscfg_file_says_it_has_no_entries_it_can_see() {
    let flagged =
        constructs("insmod blscfg\nblscfg\nmenuentry 'UEFI Firmware Settings' { fwsetup }\n");
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(flagged[0].contains("`blscfg`") && flagged[0].contains("/boot/loader/entries"));
}

#[test]
fn the_stock_shaped_fixture_raises_no_warning() {
    let host = Host::new(
        "stock-no-warning",
        include_str!("fixtures/pve2-grub.cfg"),
        include_str!("fixtures/pve2-default-grub"),
        Some(include_str!("fixtures/pve2-grubenv")),
    );
    for command in ["list-kernels", "default", "cmdline", "compare-cmdline"] {
        assert_eq!(text(&host.run(&[command]).stderr), "", "{command}");
    }
}

#[test]
fn unsupported_constructs_are_named_on_stderr_by_the_commands_that_read_grub_cfg() {
    let host = Host::new(
        "unsupported-stderr",
        "source /boot/grub/extra.cfg\nmenuentry 'A' --id a { linux /v }\n",
        "GRUB_DEFAULT=0\n",
        None,
    );
    for command in [
        &["list-kernels"][..],
        &["default"],
        &["cmdline"],
        &["cmdline", "--kernel", "1"],
    ] {
        let stderr = text(&host.run(command).stderr);
        assert!(
            stderr.contains("warning: unsupported construct: `source` of /boot/grub/extra.cfg"),
            "{command:?}: {stderr}"
        );
    }
    let out = host.run(&["--json", "list-kernels"]);
    assert!(serde_json::from_slice::<serde_json::Value>(&out.stdout).is_ok());
}

#[test]
fn a_default_set_in_grub_cfg_that_disagrees_with_etc_default_grub_is_warned_about() {
    let cfg = |default: &str| {
        format!(
            "set default=\"{default}\"\nmenuentry 'A' --id a {{ linux /a }}\nmenuentry 'B' --id b {{ linux /b }}\n"
        )
    };
    let warned = |name: &str, cfg_default: &str, grub_default: &str| {
        let host = Host::new(
            name,
            &cfg(cfg_default),
            &format!("GRUB_DEFAULT={grub_default}\n"),
            Some("recordfail=1"),
        );
        let out = host.run(&["default"]);
        assert_eq!(out.status.code(), Some(0));
        text(&out.stderr)
    };
    let stderr = warned("cfg-default-differs", "1", "0");
    assert!(
        stderr.contains(
            "warning: grub.cfg sets default=\"1\" but /etc/default/grub has GRUB_DEFAULT=\"0\""
        ) && stderr.contains("next update-grub"),
        "{stderr}"
    );
    assert!(warned("cfg-default-saved", "0", "saved").contains("GRUB_DEFAULT=\"saved\""));
    assert_eq!(warned("cfg-default-same", "0", "0"), "");
    assert_eq!(warned("cfg-default-unset", "0", ""), "");
    assert_eq!(
        warned("cfg-default-variable", "${saved_entry}", "saved"),
        ""
    );
}

#[test]
fn the_help_readme_and_manual_list_what_isnt_modeled() {
    let help = std::process::Command::new(env!("CARGO_BIN_EXE_lamboot-reader"))
        .arg("--help")
        .output()
        .unwrap();
    let help = text(&help.stdout);
    let docs = [
        ("--help", help.as_str()),
        ("README", include_str!("../README.md")),
        ("manual", include_str!("../man/lamboot-reader.1")),
    ];
    for (place, doc) in docs {
        for construct in ["`if`", "function", "source", "blscfg", "set default"] {
            let wanted = construct.trim_matches('`');
            assert!(doc.contains(wanted), "{place} doesn't mention {construct}");
        }
        assert!(
            doc.contains("unsupported construct"),
            "{place} doesn't name the warning"
        );
    }
}

#[test]
fn the_docs_claim_only_what_was_checked() {
    let help = std::process::Command::new(env!("CARGO_BIN_EXE_lamboot-reader"))
        .arg("--help")
        .output()
        .unwrap();
    let help = text(&help.stdout);
    let manual = include_str!("../man/lamboot-reader.1");
    let readme = include_str!("../README.md");
    let roadmap = include_str!("../ROADMAP.md");
    let lib = include_str!("../src/lib.rs");
    let main = include_str!("../src/bin/lamboot-reader.rs");
    for (place, doc) in [("README", readme), ("ROADMAP", roadmap)] {
        let lower = doc.to_lowercase();
        assert!(!lower.contains("validated against pve"), "{place}");
        assert!(!lower.contains("validated against proxmox"), "{place}");
        assert!(!lower.contains("validated only against"), "{place}");
    }
    assert!(
        !lib.contains("variable substitution"),
        "lib.rs claims substitution"
    );
    assert!(
        !main.contains("Print grubenv as JSON"),
        "grubenv prints text unless --json"
    );
    assert!(
        !manual.contains("Print\n.I grubenv\nas JSON"),
        "the manual repeats it"
    );
    assert!(!help.contains("right now"), "--help still says right now");
    assert!(
        readme.contains("Fedora"),
        "README doesn't mention the Fedora paths"
    );
    let readme_flat = readme.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        readme_flat.contains("not run against a real Proxmox VE"),
        "README hides what wasn't checked"
    );
}

#[test]
fn the_manual_and_changelog_carry_the_crate_version() {
    let version = env!("CARGO_PKG_VERSION");
    let manual = include_str!("../man/lamboot-reader.1");
    assert!(
        manual
            .lines()
            .next()
            .unwrap()
            .contains(&format!("\"lamboot-reader {version}\"")),
        "the manual header has another version"
    );
    assert!(
        include_str!("../CHANGELOG.md").contains(&format!("## [{version}] - ")),
        "the changelog has no entry for {version}"
    );
}

#[test]
fn a_self_referencing_assignment_cannot_grow_without_bound() {
    // Each line doubles the value: 26 lines would be 64 MiB, and the fuzz target
    // found a 1.3 KB file that asked for 2.9 GB.
    let text = format!("A=x\n{}", "A=\"$A$A\"\n".repeat(26));
    let dg = parse_default_grub_text(&text).unwrap();
    let kept: usize = dg.raw.iter().map(|(_, value)| value.len()).sum();
    assert!(
        kept < 20 * 1024 * 1024,
        "kept {kept} bytes of expanded values"
    );
    assert!(dg.raw.last().is_some_and(|(_, value)| value.contains("$A")));
}

/// The distribution's files from `tests/fixtures/layouts`, with `grub.cfg`
/// changed by `edit`, run through the real binary.
fn layout_host(name: &str, layout: &str, edit: impl Fn(&str) -> String) -> Host {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/layouts")
        .join(layout);
    let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap();
    let host = Host::new(
        name,
        &edit(&read("boot/grub2/grub.cfg")),
        &read("etc/default/grub"),
        None,
    );
    std::fs::write(host.dir.join("grubenv"), read("boot/grub2/grubenv")).unwrap();
    host
}

const NEEDS_THE_MENU: [&[&str]; 5] = [
    &["list-kernels"],
    &["default"],
    &["cmdline"],
    &["cmdline", "--kernel", "6.17.1-300.fc43.x86_64"],
    &["compare-cmdline"],
];

fn assert_refused(host: &Host, args: &[&str]) {
    for json in [&[][..], &["--json"]] {
        let out = host.run(&[args, json].concat());
        let stderr = text(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?} {json:?}: {stderr}");
        assert!(out.stdout.is_empty(), "{args:?}: {}", text(&out.stdout));
        assert!(
            stderr.starts_with("lamboot-reader: [blscfg-unread] "),
            "{args:?}: {stderr}"
        );
        assert!(stderr.contains("/boot/loader/entries"), "{stderr}");
    }
}

#[test]
fn a_menu_held_by_blscfg_is_refused_and_not_guessed() {
    for layout in ["fedora-bls", "opensuse-bls"] {
        let host = layout_host(layout, layout, str::to_string);
        for args in NEEDS_THE_MENU {
            assert_refused(&host, args);
        }
        for args in [&["grubenv"][..], &["parse-default-grub"]] {
            assert_eq!(host.run(args).status.code(), Some(0), "{args:?}");
        }
        // Without the saved grubenv the reason is still the file's entries.
        std::fs::remove_file(host.dir.join("grubenv")).unwrap();
        assert_refused(&host, &["default"]);
    }
}

#[test]
fn beside_blscfg_an_entry_is_answered_only_when_blscfg_cannot_change_it() {
    for (layout, title, id, kernel) in [
        (
            "fedora",
            "Fedora Linux (6.17.4-300.fc43.x86_64)",
            "fedora-6.17.4",
            "6.17.4-300.fc43.x86_64",
        ),
        (
            "opensuse",
            "openSUSE Leap 16.0",
            "opensuse",
            "6.12.0-160000.6-default",
        ),
    ] {
        let after = |cfg: &str| format!("{cfg}blscfg\n");
        let before = |cfg: &str| format!("blscfg\n{cfg}");
        let settings = |selector: &str| {
            format!("GRUB_DEFAULT=\"{selector}\"\nGRUB_CMDLINE_LINUX_DEFAULT=\"quiet\"\n")
        };

        let host = layout_host(&format!("{layout}-mixed-after"), layout, after);
        for selector in ["0", id, title] {
            std::fs::write(host.dir.join("default-grub"), settings(selector)).unwrap();
            for args in [&["default"][..], &["cmdline"], &["compare-cmdline"]] {
                let out = host.run(args);
                assert_eq!(out.status.code(), Some(0), "{selector} {args:?}");
                assert!(
                    text(&out.stderr).contains("unsupported construct: `blscfg`"),
                    "{}",
                    text(&out.stderr)
                );
            }
            assert!(text(&host.run(&["default"]).stdout).contains(title));
        }
        // A number past the listed items or an unknown id may name a BLS entry.
        for selector in ["2", "a-bls-entry"] {
            std::fs::write(host.dir.join("default-grub"), settings(selector)).unwrap();
            for args in [&["default"][..], &["cmdline"], &["compare-cmdline"]] {
                assert_refused(&host, args);
            }
        }
        let listed = host.run(&["list-kernels"]);
        assert_eq!(listed.status.code(), Some(0));
        assert!(text(&listed.stderr).contains("`blscfg`"));
        assert_eq!(
            host.run(&["cmdline", "--kernel", kernel]).status.code(),
            Some(0)
        );
        assert_refused(&host, &["cmdline", "--kernel", "9.9.9"]);

        // Below the BLS entries every position is shifted by their number.
        let host = layout_host(&format!("{layout}-mixed-before"), layout, before);
        for selector in ["0", id, title, ""] {
            std::fs::write(host.dir.join("default-grub"), settings(selector)).unwrap();
            for args in [&["default"][..], &["cmdline"], &["compare-cmdline"]] {
                assert_refused(&host, args);
            }
        }
    }
}
