//! Helper exit codes (contracts/helper-pipe.md §Launch), one table for both ends: the helper exits
//! with them (`i32::from`), the app reads them back from the process (`u32::from`).

pub const OK: u8 = 0;
pub const ARGS: u8 = 2;
/// The adapter could not be created; the app reports `driver_failed`.
pub const DRIVER: u8 = 10;
pub const APPLY: u8 = 11;
pub const RESTORE: u8 = 12;
pub const STATE_DIR: u8 = 13;
/// Another helper holds the single-instance lock; nothing was touched.
pub const BUSY: u8 = 14;
