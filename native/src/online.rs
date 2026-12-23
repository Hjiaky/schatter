//! Whether this machine has a way to the network, and when it comes back:
//! the web client tries the servers it gave up on again when the browser
//! says it is online again (`online` in `app.svelte.ts`), and the system
//! has no such word for a program that is not a browser. This asks for
//! what a browser asks the system for: is there a route out.
//!
//! A route is there when a UDP socket can be pointed at a public address
//! (one that is reserved for documentation, and never answers): that sends
//! nothing, and the system says at once whether it knows a way to it, on
//! Linux and on Windows alike.

use std::net::{SocketAddr, UdpSocket};

/// How often the route is looked at.
pub const EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// Whether the system knows a way out, by IPv4 or by IPv6.
pub fn route() -> bool {
    let reaches = |local: &str, to: &str| -> bool {
        let (Ok(local), Ok(to)) = (local.parse::<SocketAddr>(), to.parse::<SocketAddr>()) else {
            return false;
        };
        UdpSocket::bind(local).and_then(|s| s.connect(to)).is_ok()
    };
    reaches("0.0.0.0:0", "192.0.2.1:9") || reaches("[::]:0", "[2001:db8::1]:9")
}

/// What was seen last, to say when the network is back.
pub struct Watch {
    was: bool,
}

impl Watch {
    pub fn new(now: bool) -> Self {
        Self { was: now }
    }

    /// Takes what is seen now; true if the network was not there and is.
    pub fn back(&mut self, now: bool) -> bool {
        let back = now && !self.was;
        self.was = now;
        back
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_network_is_back_when_it_was_gone_and_is_there() {
        let mut watch = Watch::new(true);
        assert!(!watch.back(true), "it never left");
        assert!(!watch.back(false), "going is not coming back");
        assert!(!watch.back(false));
        assert!(watch.back(true), "back");
        assert!(!watch.back(true), "said once");
        // Starting without a network, the first one that comes is a return.
        let mut watch = Watch::new(false);
        assert!(watch.back(true));
    }

    #[test]
    fn looking_for_a_route_sends_nothing_and_does_not_fail() {
        // Whatever this machine has, it answers.
        let _ = route();
    }
}
