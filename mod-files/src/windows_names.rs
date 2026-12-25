/// Characters Windows refuses anywhere in a file name.
pub const RESERVED_CHARACTERS: &[u8] = b"<>:\"\\|?*";

/// Names Windows keeps for devices, whatever follows their first `.` and whatever their letter case.
pub const RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];
