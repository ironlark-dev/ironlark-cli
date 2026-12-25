use std::time::Instant;

use ironlark_mod_fetch::{AddressRead, AddressReader, CallError, ReadAddress, ReadStart};
use ureq::http::header::{CONTENT_RANGE, RANGE};
use ureq::http::{Method, Request};

use super::Address;
use crate::http::{self, SpeedFloor};
use crate::logger;

/// Reads files from the store at read addresses: https or the loopback, no redirect, and a time limit for each read
/// from the bytes it has left.
pub struct StoreReader {
    agent: ureq::Agent,
    floor: SpeedFloor,
}

impl StoreReader {
    pub fn new() -> Self {
        Self {
            agent: http::store_agent(),
            floor: SpeedFloor::STORE,
        }
    }

    #[cfg(test)]
    const fn with_floor(mut self, floor: SpeedFloor) -> Self {
        self.floor = floor;
        self
    }

    /// `bytes <start>-<end>/<length>`: where a partial answer starts.
    fn range_start(content_range: &str) -> Option<u64> {
        let (start, _) = content_range.strip_prefix("bytes ")?.split_once('-')?;
        start.parse().ok()
    }

    /// A read that sent nothing in time was cut, and may be taken up again; one that found no store was not.
    fn unanswered(address: &ReadAddress, error: &ureq::Error) -> CallError {
        match error {
            ureq::Error::Timeout(_) => CallError::Failed {
                cause: format!("{address} sent nothing in time"),
            },
            other => CallError::Unreachable {
                cause: format!("{address}: {other}"),
            },
        }
    }
}

impl AddressReader for StoreReader {
    fn read(&self, address: &ReadAddress, from: u64, size: u64) -> Result<AddressRead, CallError> {
        Address::reachable(address.as_str()).map_err(|reason| CallError::Failed {
            cause: format!(
                "the platform named a read address on {address}, which is not usable: {reason}"
            ),
        })?;
        let mut request = Request::builder().method(Method::GET).uri(address.as_str());
        if from > 0 {
            request = request.header(RANGE, format!("bytes={from}-"));
        }
        let request = request.body(()).map_err(|_| CallError::Failed {
            cause: format!("a read of {address} could not be written"),
        })?;
        let limit = self.floor.time_for(size.saturating_sub(from));
        let request = self
            .agent
            .configure_request(request)
            .timeout_recv_body(Some(limit))
            .build();
        let started = Instant::now();
        let response = self
            .agent
            .run(request)
            .map_err(|error| Self::unanswered(address, &error))?;
        let status = response.status().as_u16();
        tracing::debug!(
            target: logger::target::CLI,
            %address, status, from, limit_s = limit.as_secs(), elapsed_ms = started.elapsed().as_millis(), "read answered"
        );
        let start = match status {
            200 => ReadStart::Whole,
            206 => {
                let start = response
                    .headers()
                    .get(CONTENT_RANGE)
                    .and_then(|value| value.to_str().ok())
                    .and_then(Self::range_start)
                    .ok_or_else(|| CallError::Failed {
                        cause: format!(
                            "{address} answered part of a file without saying which part"
                        ),
                    })?;
                ReadStart::From(start)
            }
            403 => return Err(CallError::AddressEnded),
            _ => {
                return Err(CallError::Failed {
                    cause: format!("{address} answered with status {status}"),
                });
            }
        };
        Ok(AddressRead {
            start,
            body: Box::new(response.into_body().into_reader()),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::io::Read;
    use std::time::Duration;

    use super::*;
    use crate::http::stand_in::{Reply, StandIn};

    fn address(text: &str) -> Result<ReadAddress, serde_json::Error> {
        serde_json::from_value(serde_json::Value::String(text.to_string()))
    }

    #[test]
    fn a_read_from_a_byte_asks_for_that_range_and_says_where_it_started()
    -> Result<(), Box<dyn Error>> {
        let store = StandIn::answering(|request| {
            if request.range.as_deref() == Some("bytes=8-") {
                Reply::json(206, "rest").with_header("content-range", "bytes 8-11/12")
            } else {
                Reply::json(200, "whole object")
            }
        });
        let reader = StoreReader::new();
        let at = address(&format!("{}/blobs/a?X-Amz-Signature=00", store.address()))?;
        let mut read = reader.read(&at, 8, 12)?;
        assert_eq!(read.start, ReadStart::From(8));
        let mut body = String::new();
        read.body.read_to_string(&mut body)?;
        assert_eq!(body, "rest");
        assert_eq!(reader.read(&at, 0, 12)?.start, ReadStart::Whole);
        Ok(())
    }

    #[test]
    fn an_ended_address_and_an_address_off_the_rule_are_told_apart() -> Result<(), Box<dyn Error>> {
        let store = StandIn::answering(|_| Reply::json(403, ""));
        let reader = StoreReader::new();
        let at = address(&format!("{}/blobs/a?X-Amz-Signature=00", store.address()))?;
        assert!(matches!(
            reader.read(&at, 0, 1),
            Err(CallError::AddressEnded)
        ));
        let closed = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?;
        let gone = address(&format!("http://{closed}/blobs/a?X-Amz-Signature=00"))?;
        assert!(
            matches!(reader.read(&gone, 0, 1), Err(CallError::Unreachable { cause }) if !cause.contains("Signature"))
        );
        let plain = address("http://store.example.invalid/blobs/a?X-Amz-Signature=00")?;
        assert!(
            matches!(reader.read(&plain, 0, 1), Err(CallError::Failed { cause }) if !cause.contains("Signature"))
        );
        Ok(())
    }

    /// A store on the loopback that answers one read with a head for ten bytes, sends four, and then nothing.
    fn stalling_store() -> Result<String, std::io::Error> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let address = format!("http://{}", listener.local_addr()?);
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0; 1024];
                let _ = std::io::Read::read(&mut stream, &mut request);
                let _ = std::io::Write::write_all(
                    &mut stream,
                    b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\n0123",
                );
                std::thread::sleep(Duration::from_secs(10));
            }
        });
        Ok(address)
    }

    #[test]
    fn a_read_that_stalls_is_cut_once_the_floor_allows_no_more_time() -> Result<(), Box<dyn Error>>
    {
        let store = stalling_store()?;
        let floor = SpeedFloor::new(1024 * 1024, Duration::from_millis(300));
        let reader = StoreReader::new().with_floor(floor);
        let at = address(&format!("{store}/blobs/a?X-Amz-Signature=00"))?;
        let started = Instant::now();
        let mut read = reader.read(&at, 0, 10)?;
        let mut body = Vec::new();
        assert!(read.body.read_to_end(&mut body).is_err());
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
        Ok(())
    }

    #[test]
    fn a_partial_answer_says_where_it_starts() {
        assert_eq!(StoreReader::range_start("bytes 16-35/36"), Some(16));
        assert_eq!(StoreReader::range_start("bytes */36"), None);
        assert_eq!(StoreReader::range_start("items 0-1/2"), None);
    }
}
