/// The bytes a read or a hash takes from a file at once.
pub const BUFFER_BYTES: usize = 1024 * 1024;

/// How many bytes a read goes between two looks at its `Stop`.
pub const STOP_CHECK_BYTES: usize = 1024 * 1024;
