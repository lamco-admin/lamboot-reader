//! `lamboot-reader` - parse and reason about GRUB configuration on Linux hosts.
//!
//! Three input formats are handled, shown with their Debian paths (Fedora, RHEL
//! and openSUSE keep the GRUB files under `/boot/grub2`; the library reads the
//! path it's given):
//!
//! * `/boot/grub/grub.cfg` - the generated GRUB command-script that drives
//!   the boot menu. Parsed into a list of [`MenuEntry`] with title, id,
//!   kernel path, initrd path, and effective cmdline. See [`parse_grub_cfg`].
//! * `/etc/default/grub` - the shell-syntax operator config that
//!   `update-grub` sources to compose menuentries. Parsed for the keys
//!   that affect bootability ([`DefaultGrub`]). See [`parse_default_grub`].
//! * `/boot/grub/grubenv` - the persistent key/value store GRUB writes
//!   (`saved_entry`, `next_entry`, `recordfail`). See [`parse_grubenv`].
//!
//! Then a [`resolve_default`] entry point computes which menuentry GRUB
//! would actually boot given a `grub.cfg`, a `grubenv`, and a parsed
//! `/etc/default/grub`. Coupled with [`compare_cmdline`] this provides a
//! drift-detection signal - useful to host-side install/update tooling that
//! needs to know whether GRUB and `/etc/default/grub` agree.
//!
//! Scope is **Proxmox-focused** per the design research, not a full
//! cross-distro GRUB reimplementation, and it doesn't run GRUB's script language
//! (`if`, `function`, `source` and `blscfg` aren't evaluated; see
//! [`GrubCfg::unsupported`]). Specifically:
//!
//! * Linear partition + LVM root (PVE's default `pve-root` LV).
//! * One top-level menuentry + one "Advanced options" submenu of
//!   per-kernel + recovery-mode entries (PVE's `10_linux` layout).
//! * `linux` / `initrd` directives; `linuxefi` / `initrdefi` accepted as
//!   synonyms for distros that use them.
//! * `set <var>=<val>` lines are recorded in [`GrubCfg::variables`]. A `default`
//!   set there isn't used to resolve the default entry (see
//!   [`stale_cfg_default`]), and variables aren't expanded.
//! * `submenu` block recursion to find every menuentry inside.
//! * Unknown directives are skipped without erroring (graceful).
//! * `configfile`, `multiboot{,2}`, `module{,2}`, `devicetree` directives
//!   error explicitly - they signal a config shape the Proxmox parser
//!   does not yet handle.
//!
//! The parser was checked against `grub-mkconfig` output from Debian, Ubuntu,
//! Arch, openSUSE and classic-style Fedora, and a hand-written Proxmox-shaped
//! fixture. It wasn't run against a real Proxmox VE file. Beyond that it's
//! best-effort; the test suite is the canonical statement of what's supported.
//! See `tests/fixtures/` for grub.cfg test data in the shape of a Proxmox VE host's.

#![deny(rust_2018_idioms)]
#![deny(rustdoc::broken_intra_doc_links)]

pub mod default_grub;
pub mod grubenv;
mod input_file;
pub mod lexer;
pub mod parser;
pub mod resolver;

pub use default_grub::{DefaultGrub, DefaultGrubError, parse_default_grub};
pub use grubenv::{GrubEnv, GrubEnvError, parse_grubenv};
pub use parser::{
    GrubCfg, GrubCfgError, MenuEntry, MenuEntryKind, MenuItem, Submenu, UnsupportedConstruct,
    parse_grub_cfg,
};
pub use resolver::{
    CmdlineDrift, ResolveError, ResolvedDefault, compare_cmdline, resolve_default,
    stale_cfg_default,
};

/// Crate version string, surfaced via the `lamboot-reader --version`
/// CLI. Wired here so the lib has a stable version surface independent
/// of `env!("CARGO_PKG_VERSION")` call sites scattered across modules.
pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");
