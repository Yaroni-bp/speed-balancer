//! Pipe-peer identity rule of handoff-pipe.md: the other end must be our sibling exe (same install
//! dir) running as our user. Paths come from `QueryFullProcessImageNameW` on both sides.

/// Image name of the app (the host checks the pipe server against it).
pub const APP_EXE: &str = "speedbalancer.exe";
/// Image name of the host (the app checks the pipe client against it).
pub const HOST_EXE: &str = "sb-nmhost.exe";

/// Per-user pipe name prefix; the user's SID string follows (handoff-pipe.md §Pipe).
const PIPE_PREFIX: &str = r"\\.\pipe\speedbalancer-handoff-";

/// Pipe names are machine-wide; the SID keeps two signed-in users apart.
pub fn pipe_name(user_sid: &str) -> String {
    format!("{PIPE_PREFIX}{user_sid}")
}

/// Directory of a full Win32 image path (`C:\dir\x.exe` -> `C:\dir`).
pub fn image_dir(image: &str) -> Option<&str> {
    image
        .rsplit_once('\\')
        .map(|(dir, _)| dir)
        .filter(|d| !d.is_empty())
}

/// `<own image's dir>\<exe>`: the only image the peer may have.
pub fn sibling_image(own_image: &str, exe: &str) -> Option<String> {
    image_dir(own_image).map(|dir| format!("{dir}\\{exe}"))
}

/// Full-path ordinal compare, ASCII case folded only (no prefix or suffix match), plus an exact SID.
/// Full Unicode case mapping would let `ﬁ` match `FI`, which NTFS treats as different names.
pub fn peer_matches(expected_image: &str, own_sid: &str, image: &str, sid: &str) -> bool {
    !own_sid.is_empty() && own_sid == sid && expected_image.eq_ignore_ascii_case(image)
}
