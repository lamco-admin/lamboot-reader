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
