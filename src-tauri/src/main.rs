// Release builds run without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    speedbalancer_lib::run();
}

/// The shell is Windows-only; other targets build an empty binary.
#[cfg(not(windows))]
fn main() {}
