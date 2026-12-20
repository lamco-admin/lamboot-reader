// Copyright 2026 Lamco Development LLC
//
// Licensed under the MIT OR Apache-2.0 license.

//! Fuzzes default-entry resolution over the three files together: the input is
//! grub.cfg, grubenv and /etc/default/grub text separated by NUL bytes.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut parts = data.splitn(3, |&byte| byte == 0);
    let mut next = || String::from_utf8_lossy(parts.next().unwrap_or_default()).into_owned();
    let (cfg, env, default_grub) = (next(), next(), next());
    let (Ok(cfg), Ok(env), Ok(default_grub)) = (
        lamboot_reader::parser::parse_grub_cfg_text(&cfg),
        lamboot_reader::grubenv::parse_grubenv_text(&env),
        lamboot_reader::default_grub::parse_default_grub_text(&default_grub),
    ) else {
        return;
    };
    let _ = lamboot_reader::resolve_default(&cfg, &env, &default_grub);
    for entry in &cfg.entries {
        let _ = lamboot_reader::compare_cmdline(entry, &default_grub);
    }
});
