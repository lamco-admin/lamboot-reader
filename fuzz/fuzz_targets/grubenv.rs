// Copyright 2026 Lamco Development LLC
//
// Licensed under the MIT OR Apache-2.0 license.

//! Fuzzes the grubenv parser, a fixed-size block file in /boot/grub.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = lamboot_reader::grubenv::parse_grubenv_text(&String::from_utf8_lossy(data));
});
