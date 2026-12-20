// Copyright 2026 Lamco Development LLC
//
// Licensed under the MIT OR Apache-2.0 license.

//! Fuzzes the /etc/default/grub parser.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = lamboot_reader::default_grub::parse_default_grub_text(&String::from_utf8_lossy(data));
});
