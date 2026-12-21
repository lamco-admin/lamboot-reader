//! Behavior of the parser and resolver on realistic input, through the public API.

#![expect(clippy::unwrap_used)]

use lamboot_reader::grubenv::parse_grubenv_text;
use lamboot_reader::parser::parse_grub_cfg_text;
use lamboot_reader::resolver::ResolveReason;
use lamboot_reader::{DefaultGrub, ResolveError, resolve_default};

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
fn a_numeric_default_past_the_last_item_is_out_of_range() {
    let err = resolve(MENU, "3", "").unwrap_err();
    assert!(
        matches!(err, ResolveError::IndexOutOfRange { idx: 3, count: 3 }),
        "{err}"
    );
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
fn a_bare_id_that_lives_inside_a_submenu_still_resolves() {
    assert_eq!(
        resolve(MENU, "adv-61", "").unwrap().entry.title,
        "Debian, 6.1"
    );
}

#[test]
fn a_path_through_an_entry_or_to_nothing_is_not_found() {
    assert!(matches!(
        resolve(MENU, "0>0", "").unwrap_err(),
        ResolveError::NotFound { .. }
    ));
    assert!(matches!(
        resolve(MENU, "advanced>nope", "").unwrap_err(),
        ResolveError::NotFound { .. }
    ));
    assert!(matches!(
        resolve(MENU, "advanced", "").unwrap_err(),
        ResolveError::SelectsSubmenu { .. }
    ));
}
