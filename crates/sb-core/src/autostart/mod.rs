//! Launch with Windows (L07, ARCHITECTURE §15.5): Run-value command and approval decoding.

use std::path::Path;

use crate::api::{AppError, AutostartApproval, ErrorCode};

/// Launch flag in the Run value: start hidden in the tray (also ignored by `input::parse_incoming`).
pub const AUTOSTART_ARG: &str = "--autostart";
/// StartupApproved data: an odd first byte means the user turned the entry off in Windows.
const DISABLED_BIT: u8 = 0x01;

/// The Run value text: `"<exe>" --autostart`. Callers pass only the running process's own image path.
pub fn run_command(exe: &Path) -> String {
    format!("\"{}\" {AUTOSTART_ARG}", exe.display())
}

/// `run_command` for a path that can be quoted safely: absolute, valid Unicode and free of `"`.
/// Anything else is `autostart_failed` (a lossy or broken command line would start something else).
pub fn checked_run_command(exe: &Path) -> Result<String, AppError> {
    let text = exe.to_str().filter(|t| !t.contains('"'));
    match text {
        Some(_) if exe.is_absolute() => Ok(run_command(exe)),
        _ => Err(AppError::new(ErrorCode::AutostartFailed)),
    }
}

/// True unless `value` is exactly `"<exe>" --autostart` (path compared case-insensitively, as Windows does).
pub fn needs_rewrite(value: &str, exe: &Path) -> bool {
    let Some(exe_text) = exe.to_str() else {
        return true;
    };
    let parsed = value
        .strip_prefix('"')
        .and_then(|rest| rest.split_once('"'))
        .and_then(|(path, tail)| Some(path).zip(tail.strip_prefix(' ')));
    match parsed {
        Some((path, flag)) => flag != AUTOSTART_ARG || !path.eq_ignore_ascii_case(exe_text),
        None => true,
    }
}

/// StartupApproved\Run data: first byte odd = disabled in Windows; empty or missing = approved.
pub fn decode_approval(bytes: &[u8]) -> AutostartApproval {
    match bytes.first() {
        Some(first) if first & DISABLED_BIT != 0 => AutostartApproval::DisabledInWindows,
        _ => AutostartApproval::Approved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::parse_incoming;

    const EXE: &str = r"C:\Program Files\speedbalancer\speedbalancer.exe";

    #[test]
    fn run_command_quotes_paths_with_spaces() {
        assert_eq!(
            run_command(Path::new(EXE)),
            r#""C:\Program Files\speedbalancer\speedbalancer.exe" --autostart"#
        );
    }

    #[test]
    fn checked_run_command_rejects_quotes_and_relative_paths() {
        // Absolute on the test host, so only the quote rejects it.
        let quoted_text = std::env::temp_dir().join("a\"b").join("speedbalancer.exe");
        let quoted = quoted_text.as_path();
        let relative = Path::new(r"speedbalancer.exe");
        for bad in [quoted, relative] {
            let err = checked_run_command(bad).unwrap_err();
            assert_eq!(err.code, ErrorCode::AutostartFailed);
        }
    }

    #[cfg(windows)]
    #[test]
    fn checked_run_command_accepts_the_install_path() {
        assert_eq!(
            checked_run_command(Path::new(EXE)).ok(),
            Some(run_command(Path::new(EXE)))
        );
    }

    #[test]
    fn needs_rewrite_false_only_for_an_exact_match() {
        let exe = Path::new(EXE);
        let upper = format!("\"{}\" --autostart", EXE.to_uppercase());
        assert!(!needs_rewrite(&run_command(exe), exe));
        assert!(!needs_rewrite(&upper, exe));
    }

    #[test]
    fn needs_rewrite_true_for_other_exe_or_missing_flag() {
        let exe = Path::new(EXE);
        let cases = [
            r#""C:\Users\u\Downloads\speedbalancer.exe" --autostart"#.to_owned(),
            format!("\"{EXE}\""),
            format!("\"{EXE}\" --AUTOSTART"),
            format!("\"{EXE}\" --autostart --other"),
            format!("{EXE} --autostart"),
            String::new(),
        ];
        for value in &cases {
            assert!(needs_rewrite(value, exe), "{value}");
        }
    }

    #[test]
    fn decode_approval_odd_first_byte_is_disabled() {
        let disabled = [0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let enabled = [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            decode_approval(&disabled),
            AutostartApproval::DisabledInWindows
        );
        assert_eq!(decode_approval(&enabled), AutostartApproval::Approved);
        assert_eq!(decode_approval(&[]), AutostartApproval::Approved);
    }

    #[test]
    fn system_open_accepts_only_the_enum_target() {
        use crate::api::{SystemOpenReq, SystemPage};
        let ok: SystemOpenReq = serde_json::from_str(r#"{"target":"startupApps"}"#).unwrap();
        assert_eq!(ok.target, SystemPage::StartupApps);
        let rejected = [
            r#"{"target":"ms-settings:startupapps"}"#,
            r#"{"target":"startupApps","uri":"calc.exe"}"#,
            r#"{}"#,
        ];
        for raw in rejected {
            assert!(serde_json::from_str::<SystemOpenReq>(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn launch_flags_yield_no_incoming_items() {
        let args = [AUTOSTART_ARG.to_owned(), "--from-browser".to_owned()];
        assert!(parse_incoming(&args).is_empty());
    }
}
