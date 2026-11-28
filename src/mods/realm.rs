use std::fmt;
use std::str::FromStr;

use super::ModError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Realm {
    Server,
    Client,
}

impl Realm {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Client => "client",
        }
    }
}

impl fmt::Display for Realm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Realms {
    Server,
    Client,
    Both,
}

impl Realms {
    pub const ALL: [Self; 3] = [Self::Server, Self::Client, Self::Both];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Client => "client",
            Self::Both => "server,client",
        }
    }

    pub const fn as_slice(self) -> &'static [Realm] {
        match self {
            Self::Server => &[Realm::Server],
            Self::Client => &[Realm::Client],
            Self::Both => &[Realm::Server, Realm::Client],
        }
    }
}

impl FromStr for Realms {
    type Err = ModError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let unknown = || ModError::UnknownRealms {
            text: text.to_string(),
        };
        let (mut server, mut client) = (false, false);
        for part in text.split(',') {
            match part.trim() {
                "server" if !server => server = true,
                "client" if !client => client = true,
                _ => return Err(unknown()),
            }
        }
        match (server, client) {
            (true, true) => Ok(Self::Both),
            (true, false) => Ok(Self::Server),
            (false, true) => Ok(Self::Client),
            (false, false) => Err(unknown()),
        }
    }
}

impl fmt::Display for Realms {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_set_of_realms_parses_from_the_text_it_prints() {
        for realms in Realms::ALL {
            assert_eq!(realms.as_str().parse(), Ok(realms));
        }
    }

    #[test]
    fn the_order_written_does_not_matter() {
        assert_eq!("client,server".parse(), Ok(Realms::Both));
    }

    #[test]
    fn both_realms_are_the_server_and_then_the_client() {
        assert_eq!(Realms::Both.as_slice(), &[Realm::Server, Realm::Client]);
    }

    #[test]
    fn anything_that_is_not_a_set_of_realms_is_refused() {
        for text in ["", "both", "server,server", "server,", "host"] {
            assert!(
                matches!(text.parse::<Realms>(), Err(ModError::UnknownRealms { .. })),
                "{text:?} was accepted"
            );
        }
    }
}
