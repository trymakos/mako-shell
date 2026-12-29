#![forbid(unsafe_code)]

//! Pure protocol for the first shell control channel.
//!
//! Transport is a newline-delimited JSON stream over a Windows named pipe. This
//! crate owns the messages and framing; the host owns the named-pipe transport
//! so the protocol can later move to the shared `mako-ipc` crate unchanged.

mod framing;
mod names;
mod protocol;
mod status;

pub use framing::{read_message, write_message};
pub use names::{default_pipe_name, pipe_name_for};
pub use protocol::{Request, Response};
pub use status::{ShellStatus, StatusSize};
