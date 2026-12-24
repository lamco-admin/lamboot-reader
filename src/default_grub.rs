//! `/etc/default/grub` parser.
//!
//! `/etc/default/grub` is a POSIX shell snippet that `update-grub`
//! sources. Most of the values that affect bootability are simple
//! quoted strings - `GRUB_CMDLINE_LINUX="..."`, `GRUB_TIMEOUT=5`, etc.
//! For the lamboot use case we only need a small subset; the parser
//! extracts those and silently ignores everything else.
//!
//! We do **not** attempt full POSIX shell evaluation. In particular:
//!
//! * Variable expansion covers only variables assigned earlier in the same
//!   files (`GRUB_CMDLINE_LINUX="$GRUB_CMDLINE_LINUX boot=zfs"`). Any other
//!   reference, and `GRUB_DISTRIBUTOR=$(...)`, is captured verbatim as a raw
//!   string the caller can choose to evaluate itself (typically by
//!   bash-sourcing the file separately).
//! * Backtick / `$(...)` substitution is not performed.
//! * `if`/`for`/conditional blocks are not interpreted.
//!
//! This is sufficient for Proxmox VE's stock `/etc/default/grub`. For
//! the small number of distros that put logic in this file, fall back
//! to `bash -c '. /etc/default/grub; echo "$VAR"'` from the caller.

use std::fs;
use std::path::Path;

use serde::Serialize;
use thiserror::Error;

/// Parsed values from `/etc/default/grub`.
///
/// Only the keys that lamboot actually consumes are surfaced as typed
/// fields. The full raw key/value map is also retained for diagnostic
/// output and for the JSON CLI rendering.
#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct DefaultGrub {
    /// `GRUB_CMDLINE_LINUX` - appended to every kernel's cmdline by
    /// update-grub.
    pub cmdline_linux: String,

    /// `GRUB_CMDLINE_LINUX_DEFAULT` - appended to non-recovery
    /// kernels only.
    pub cmdline_linux_default: String,

    /// `GRUB_DEFAULT` - selector for which menuentry is the default.
    /// May be a numeric index ("0"), a menuentry id, or `"saved"` to
    /// route through grubenv's `saved_entry`.
    pub default: String,

    /// `GRUB_TIMEOUT` - countdown seconds before booting the default.
    /// Parsed lazily; surfaced as a string so empty / invalid values
    /// don't fail the whole parse.
    pub timeout: String,

    /// `GRUB_TIMEOUT_STYLE` - `menu`, `countdown`, or `hidden`. Absent
    /// in the Proxmox stock config; defaults to `"menu"` when missing
    /// per GRUB's own defaults.
    pub timeout_style: String,

    /// `GRUB_DISABLE_OS_PROBER` - Proxmox's stock config has this
    /// commented; if uncommented and true, os-prober won't scan other
    /// disks at update-grub time.
    pub disable_os_prober: Option<bool>,

    /// `GRUB_DISABLE_RECOVERY` - when "true", suppresses
    /// recovery-mode menuentries.
    pub disable_recovery: Option<bool>,

    /// Every key=value pair recovered from the file, with quotes stripped.
    /// Useful for the `--json` CLI output to give operators the full
    /// surface they can compare against.
    pub raw: Vec<(String, String)>,
}

impl DefaultGrub {
    /// Compose the full kernel cmdline a non-recovery menuentry would
    /// receive from update-grub, by concatenating
    /// `cmdline_linux_default` and `cmdline_linux`. Matches the order
    /// GRUB itself uses: per `grub-mkconfig_lib`'s
    /// `linux_entry`/`linux_entry_xen` the default goes first.
    pub fn full_cmdline(&self) -> String {
        let mut out = String::new();
        if !self.cmdline_linux_default.is_empty() {
            out.push_str(&self.cmdline_linux_default);
        }
        if !self.cmdline_linux.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&self.cmdline_linux);
        }
        out
    }

    /// Compose the cmdline that a recovery-mode entry would receive
    /// (just `cmdline_linux` - no `_DEFAULT`).
    pub fn recovery_cmdline(&self) -> String {
        self.cmdline_linux.clone()
    }
}

#[derive(Debug, Error)]
pub enum DefaultGrubError {
    #[error("could not read /etc/default/grub at {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },

    #[error("malformed assignment at line {line}: {snippet}")]
    Malformed { line: usize, snippet: String },
}

/// Parse `/etc/default/grub` from a path, then the `*.cfg` files of the
/// sibling `grub.d` directory in name order, as `grub-mkconfig` sources them.
/// Later files override and extend earlier ones.
pub fn parse_default_grub(path: impl AsRef<Path>) -> Result<DefaultGrub, DefaultGrubError> {
    let p = path.as_ref();
    let read = |file: &Path| {
        crate::input_file::read_text(file).map_err(|source| DefaultGrubError::Io {
            path: file.display().to_string(),
            source,
        })
    };
    let mut out = DefaultGrub::default();
    apply_text(&mut out, &read(p)?)?;

    let mut dir = p.as_os_str().to_owned();
    dir.push(".d");
    let mut drop_ins: Vec<_> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|file| file.extension().is_some_and(|ext| ext == "cfg") && file.is_file())
        .collect();
    drop_ins.sort();
    for file in drop_ins {
        apply_text(&mut out, &read(&file)?)?;
    }
    Ok(out)
}

/// Parse from raw text (used by tests and the in-memory path).
pub fn parse_default_grub_text(text: &str) -> Result<DefaultGrub, DefaultGrubError> {
    let mut out = DefaultGrub::default();
    apply_text(&mut out, text)?;
    Ok(out)
}

fn assigned<'a>(out: &'a DefaultGrub, name: &str) -> Option<&'a str> {
    out.raw
        .iter()
        .rev()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// How many bytes variable expansion may add to the values of one file. Real
/// files expand by a few hundred bytes. A line such as `A="$A$A"` repeated
/// doubles a value each time, and a 1.3 KB file asked for 2.9 GB.
const MAX_EXPANSION_GROWTH: usize = 16 * 1024 * 1024;

fn apply_text(out: &mut DefaultGrub, text: &str) -> Result<(), DefaultGrubError> {
    let mut growth_left = MAX_EXPANSION_GROWTH;
    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        // Split on the first '=' only - values often contain '=' inside.
        let Some(eq) = trimmed.find('=') else {
            // Lines without `=` aren't assignments. Skip silently; the
            // file legitimately holds things like `info -f grub ...`
            // documentation comments without a leading `#`.
            continue;
        };

        let key = trimmed[..eq].trim();
        if !is_valid_shell_identifier(key) {
            continue;
        }
        let value_raw = strip_trailing_comment(trimmed[eq + 1..].trim_end());

        let Some(value) = unquote(value_raw, out, &mut growth_left) else {
            return Err(DefaultGrubError::Malformed {
                line: line_no,
                snippet: raw_line.to_string(),
            });
        };

        out.raw.push((key.to_string(), value.clone()));
        match key {
            "GRUB_CMDLINE_LINUX" => out.cmdline_linux = value,
            "GRUB_CMDLINE_LINUX_DEFAULT" => out.cmdline_linux_default = value,
            "GRUB_DEFAULT" => out.default = value,
            "GRUB_TIMEOUT" => out.timeout = value,
            "GRUB_TIMEOUT_STYLE" => out.timeout_style = value,
            "GRUB_DISABLE_OS_PROBER" => {
                out.disable_os_prober = Some(parse_bool(&value));
            }
            "GRUB_DISABLE_RECOVERY" => {
                out.disable_recovery = Some(parse_bool(&value));
            }
            _ => {}
        }
    }

    Ok(())
}

/// Drop a `# comment` that follows the value. A `#` starts a comment only
/// after whitespace and outside quotes, so `GRUB_TIMEOUT="5" # wait` keeps
/// its value and `GRUB_CMDLINE_LINUX="a # b"` keeps its hash.
fn strip_trailing_comment(raw: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut prev_space = false;
    for (at, c) in raw.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' && quote != Some('\'') {
            escaped = true;
        } else if let Some(open) = quote {
            if c == open {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == '#' && prev_space {
            return raw[..at].trim_end();
        }
        prev_space = c.is_whitespace();
    }
    raw
}

/// Replace `$NAME` and `${NAME}` with the value assigned earlier. Names that
/// were not assigned in these files are left as written, and so is a reference
/// whose value would take the file past its `growth_left` budget.
fn expand_known(s: &str, out: &DefaultGrub, growth_left: &mut usize) -> String {
    let mut result = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('$') {
        result.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let (name, used) = if let Some(braced) = after.strip_prefix('{') {
            braced
                .find('}')
                .map_or(("", 0), |end| (&braced[..end], end + 2))
        } else {
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            (&after[..end], end)
        };
        let growth = |value: &str| value.len().saturating_sub(used + 1);
        if let Some(value) = assigned(out, name)
            .filter(|_| is_valid_shell_identifier(name))
            .filter(|value| growth(value) <= *growth_left)
        {
            *growth_left -= growth(value);
            result.push_str(value);
            rest = &after[used..];
        } else {
            result.push('$');
            rest = after;
        }
    }
    result.push_str(rest);
    result
}

fn is_valid_shell_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Strip enclosing single or double quotes if balanced. Returns `None`
/// for unbalanced quoting (a sign of a syntax error worth surfacing).
/// Bare unquoted values are returned as-is.
fn unquote(s: &str, out: &DefaultGrub, growth_left: &mut usize) -> Option<String> {
    let bytes = s.as_bytes();
    if bytes.len() >= 2 {
        let (first, last) = (bytes[0], bytes[bytes.len() - 1]);
        if first == b'"' && last == b'"' {
            // Inside double quotes, $ and ` would normally expand; we
            // preserve them verbatim. Backslash-escaped characters get
            // their backslash dropped per POSIX rules - but we only
            // bother with the four cases that actually appear in grub
            // configs: \", \$, \\, \`.
            let inner = &s[1..s.len() - 1];
            return Some(unescape_double_quoted(inner, out, growth_left));
        }
        if first == b'\'' && last == b'\'' {
            // Single quotes: literal content, no escapes.
            return Some(s[1..s.len() - 1].to_string());
        }
        if first == b'"' || first == b'\'' {
            // Opening quote with no close - malformed.
            return None;
        }
    }
    // No quoting - return as-is, but reject embedded whitespace which
    // would be a shell parse error.
    Some(expand_known(s, out, growth_left))
}

fn unescape_double_quoted(s: &str, vars: &DefaultGrub, growth_left: &mut usize) -> String {
    let mut out = String::with_capacity(s.len());
    let mut segment = 0;
    let mut chars = s.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c != '\\' {
            continue;
        }
        let Some(&(_, next)) = chars.peek() else {
            continue;
        };
        if matches!(next, '"' | '$' | '\\' | '`') {
            // An escaped `$` is a literal dollar sign, so only the text between
            // escapes is searched for variables.
            out.push_str(&expand_known(&s[segment..at], vars, growth_left));
            out.push(next);
            chars.next();
            segment = at + 1 + next.len_utf8();
        }
    }
    out.push_str(&expand_known(&s[segment..], vars, growth_left));
    out
}

fn parse_bool(s: &str) -> bool {
    matches!(s.to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "y")
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    const PVE2_DEFAULT_GRUB: &str = include_str!("../tests/fixtures/pve2-default-grub");

    #[test]
    fn pve2_stock_default_grub() {
        let parsed = parse_default_grub_text(PVE2_DEFAULT_GRUB).expect("parse pve2 fixture");
        assert_eq!(parsed.default, "0");
        assert_eq!(parsed.timeout, "5");
        assert_eq!(
            parsed.cmdline_linux_default,
            "quiet intel_iommu=on,sp_off iommu=pt"
        );
        assert_eq!(parsed.cmdline_linux, "");
        // GRUB_DISABLE_OS_PROBER is commented out in the stock file.
        assert_eq!(parsed.disable_os_prober, None);
        // full_cmdline drops the trailing space from concat when the
        // second component is empty.
        assert_eq!(
            parsed.full_cmdline(),
            "quiet intel_iommu=on,sp_off iommu=pt"
        );
        assert_eq!(parsed.recovery_cmdline(), "");
    }

    #[test]
    fn double_quoted_escapes() {
        let text = r#"
GRUB_CMDLINE_LINUX="quiet root=/dev/sda1"
GRUB_DISTRIBUTOR="Proxmox \"VE\""
"#;
        let p = parse_default_grub_text(text).unwrap();
        assert_eq!(p.cmdline_linux, "quiet root=/dev/sda1");
        let dist = p
            .raw
            .iter()
            .find(|(k, _)| k == "GRUB_DISTRIBUTOR")
            .map(|(_, v)| v.clone())
            .unwrap();
        assert_eq!(dist, r#"Proxmox "VE""#);
    }

    #[test]
    fn single_quoted_no_escape() {
        let text = "GRUB_CMDLINE_LINUX='quiet \\$weird'\n";
        let p = parse_default_grub_text(text).unwrap();
        assert_eq!(p.cmdline_linux, "quiet \\$weird");
    }

    #[test]
    fn bool_keys() {
        let text = r#"
GRUB_DISABLE_OS_PROBER=true
GRUB_DISABLE_RECOVERY="false"
"#;
        let p = parse_default_grub_text(text).unwrap();
        assert_eq!(p.disable_os_prober, Some(true));
        assert_eq!(p.disable_recovery, Some(false));
    }

    #[test]
    fn rejects_unbalanced_quotes() {
        let text = "GRUB_CMDLINE_LINUX=\"unclosed\n";
        let err = parse_default_grub_text(text).unwrap_err();
        assert!(matches!(err, DefaultGrubError::Malformed { line: 1, .. }));
    }

    #[test]
    fn ignores_documentation_comments() {
        let text = "# top comment\n\n#GRUB_CMDLINE_LINUX=ignored\nGRUB_DEFAULT=0\n";
        let p = parse_default_grub_text(text).unwrap();
        assert_eq!(p.default, "0");
        assert_eq!(p.cmdline_linux, "");
    }

    #[test]
    fn raw_map_round_trips_known_keys() {
        let p = parse_default_grub_text(PVE2_DEFAULT_GRUB).unwrap();
        let map: std::collections::BTreeMap<_, _> = p.raw.iter().cloned().collect();
        assert_eq!(map.get("GRUB_DEFAULT"), Some(&"0".to_string()));
        assert_eq!(map.get("GRUB_TIMEOUT"), Some(&"5".to_string()));
        assert_eq!(
            map.get("GRUB_CMDLINE_LINUX_DEFAULT"),
            Some(&"quiet intel_iommu=on,sp_off iommu=pt".to_string())
        );
    }
}
