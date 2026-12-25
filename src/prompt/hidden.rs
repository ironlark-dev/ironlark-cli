use std::io;

use dialoguer::console::Term;

/// One line typed with nothing shown; the interrupt key ends the process as it would anywhere.
#[cfg(unix)]
pub fn read_line(term: &Term) -> io::Result<String> {
    match unix::read_quietly()? {
        unix::Typed::Line(line) => {
            term.write_line("")?;
            Ok(line)
        }
        unix::Typed::Interrupted => {
            unix::interrupt_self();
            Err(io::ErrorKind::Interrupted.into())
        }
    }
}

/// The console reads keys without echo and never changes the console's mode, so nothing needs restoring.
#[cfg(not(unix))]
pub fn read_line(term: &Term) -> io::Result<String> {
    term.read_secure_line()
}

#[cfg(unix)]
mod unix {
    use std::io;
    use std::mem::MaybeUninit;
    use std::os::fd::{AsRawFd as _, RawFd};

    pub enum Typed {
        Line(String),
        Interrupted,
    }

    enum Step {
        Typing,
        Done,
        Interrupted,
    }

    /// The terminal's own keys for ending, erasing and interrupting a line.
    struct Keys {
        interrupt: u8,
        erase: u8,
        kill: u8,
        end: u8,
    }

    /// Echo, line editing and the interrupt signal stay off until the guard drops, on every way out.
    struct QuietTerminal {
        fd: RawFd,
        saved: libc::termios,
    }

    impl QuietTerminal {
        fn enter(fd: RawFd) -> io::Result<Self> {
            let mut saved = MaybeUninit::<libc::termios>::uninit();
            // tcgetattr only writes into the struct it is given.
            if unsafe { libc::tcgetattr(fd, saved.as_mut_ptr()) } != 0 {
                return Err(io::Error::last_os_error());
            }
            // tcgetattr succeeded, so it filled every field.
            let saved = unsafe { saved.assume_init() };
            let mut quiet = saved;
            quiet.c_lflag &= !(libc::ECHO | libc::ICANON | libc::ISIG);
            quiet.c_cc[libc::VMIN] = 1;
            quiet.c_cc[libc::VTIME] = 0;
            // tcsetattr only reads the settings, a copy of the terminal's own.
            if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &raw const quiet) } != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { fd, saved })
        }

        const fn keys(&self) -> Keys {
            Keys {
                interrupt: self.saved.c_cc[libc::VINTR],
                erase: self.saved.c_cc[libc::VERASE],
                kill: self.saved.c_cc[libc::VKILL],
                end: self.saved.c_cc[libc::VEOF],
            }
        }
    }

    impl Drop for QuietTerminal {
        fn drop(&mut self) {
            // tcsetattr only reads the settings saved when the guard was made.
            if unsafe { libc::tcsetattr(self.fd, libc::TCSADRAIN, &raw const self.saved) } != 0 {
                tracing::warn!(
                    target: crate::logger::target::CLI,
                    error = %io::Error::last_os_error(),
                    "the terminal's settings could not be restored"
                );
            }
        }
    }

    pub fn read_quietly() -> io::Result<Typed> {
        let stdin = io::stdin();
        let quiet = QuietTerminal::enter(stdin.as_raw_fd())?;
        read_keys(&mut stdin.lock(), &quiet.keys())
    }

    fn read_keys(input: &mut impl io::Read, keys: &Keys) -> io::Result<Typed> {
        let mut typed = Vec::new();
        let mut byte = [0];
        loop {
            if input.read(&mut byte)? == 0 {
                break;
            }
            let [pressed] = byte;
            match press(&mut typed, pressed, keys) {
                Step::Typing => {}
                Step::Done => break,
                Step::Interrupted => return Ok(Typed::Interrupted),
            }
        }
        String::from_utf8(typed)
            .map(Typed::Line)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "the typed text is not UTF-8"))
    }

    fn press(typed: &mut Vec<u8>, pressed: u8, keys: &Keys) -> Step {
        match pressed {
            b'\r' | b'\n' => Step::Done,
            _ if pressed == keys.interrupt => Step::Interrupted,
            _ if pressed == keys.end => Step::Done,
            _ if pressed == keys.erase || pressed == BACKSPACE => {
                while let Some(byte) = typed.pop() {
                    if byte & 0b1100_0000 != 0b1000_0000 {
                        break;
                    }
                }
                Step::Typing
            }
            _ if pressed == keys.kill => {
                typed.clear();
                Step::Typing
            }
            _ => {
                typed.push(pressed);
                Step::Typing
            }
        }
    }

    const BACKSPACE: u8 = 0x08;

    /// Ends the process by the interrupt signal, as Ctrl-C does; returns only where that signal is ignored.
    pub fn interrupt_self() {
        // raise only sends a signal to this process; no handler is installed, so the default ends it.
        unsafe {
            libc::raise(libc::SIGINT);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const KEYS: Keys = Keys {
            interrupt: 0x03,
            erase: 0x7f,
            kill: 0x15,
            end: 0x04,
        };

        fn after(mut pressed: &[u8]) -> Typed {
            match read_keys(&mut pressed, &KEYS) {
                Ok(typed) => typed,
                Err(error) => panic!("{error}"),
            }
        }

        fn line_after(keys: &[u8]) -> String {
            match after(keys) {
                Typed::Line(text) => text,
                Typed::Interrupted => panic!("interrupted"),
            }
        }

        #[test]
        fn erasing_removes_one_whole_character() {
            assert_eq!(line_after("pé\x7fa\n".as_bytes()), "pa");
            assert_eq!(line_after(b"ab\x08\x08\x08c\r"), "c");
        }

        #[test]
        fn the_kill_key_clears_what_was_typed() {
            assert_eq!(line_after(b"abc\x15d\n"), "d");
        }

        #[test]
        fn the_end_key_ends_the_line() {
            assert_eq!(line_after(b"ab\x04"), "ab");
        }

        #[test]
        fn the_end_of_input_ends_the_line() {
            assert_eq!(line_after(b"ab"), "ab");
        }

        #[test]
        fn the_interrupt_key_ends_the_prompt_unanswered() {
            assert!(matches!(after(b"ab\x03cd\n"), Typed::Interrupted));
        }
    }
}
