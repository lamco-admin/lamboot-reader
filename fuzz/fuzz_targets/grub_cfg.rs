// Copyright 2026 Lamco Development LLC
//
// Licensed under the MIT OR Apache-2.0 license.

//! Fuzzes the grub.cfg lexer and parser, which read a file the distro generated
//! and that anyone with write access to /boot can change.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let _ = lamboot_reader::lexer::tokenize(&text);
    let _ = lamboot_reader::parser::parse_grub_cfg_text(&text);
});
