//! Behavior of the parser and resolver on realistic input, through the public API.

#![expect(clippy::unwrap_used)]

use lamboot_reader::parser::parse_grub_cfg_text;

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
