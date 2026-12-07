//! Where reading stopped, as the web client keeps it (`server.svelte.ts`,
//! `onReady`): a channel the server has no position for is read as far as
//! it was here before, or, the first time it is seen, as far as it goes, so
//! that its whole past does not count as unread. A server with `read` is
//! told; one without keeps it only here (`Store::read_marks`), or every
//! channel would be unread after each start.

use std::collections::{BTreeMap, HashMap};

use schatter_core::wire::Channel;

/// What came of settling one `ready`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settled {
    /// Positions to tell the server (where it has `read`), channel and
    /// sequence number.
    pub tell: Vec<(String, i64)>,
    /// The positions to keep here, if they changed.
    pub keep: Option<BTreeMap<String, i64>>,
}

/// Sets what the server has no position for. `before`: what this client
/// held of the same server before (a connection that came back keeps what
/// was read since, which may not have reached the server). `kept`: what is
/// kept here. `has_read`: whether the server keeps positions.
pub fn settle(
    channels: &mut [Channel],
    before: &HashMap<String, i64>,
    kept: &BTreeMap<String, i64>,
    has_read: bool,
    chat: impl Fn(&Channel) -> bool,
) -> Settled {
    let mut settled = Settled::default();
    let mut dirty = false;
    for c in channels.iter_mut() {
        let chats = chat(c);
        if let Some(old) = before.get(&c.id) {
            // What was read since may not have reached the server yet.
            c.read_seq = Some(c.read_seq.map_or(*old, |r| r.max(*old)));
            continue;
        }
        if c.read_seq.is_some() {
            continue;
        }
        // First time this channel is seen: not all of it is unread.
        let at = kept.get(&c.id).copied().unwrap_or(c.last_seq);
        c.read_seq = Some(at);
        if has_read {
            if chats {
                settled.tell.push((c.id.clone(), at));
            }
        } else if !kept.contains_key(&c.id) {
            dirty = true;
        }
    }
    if dirty {
        settled.keep = Some(positions(channels));
    }
    settled
}

/// The positions of the channels there are now: all that is kept of a
/// server, so that a channel deleted since is not kept for ever.
pub fn positions(channels: &[Channel]) -> BTreeMap<String, i64> {
    channels
        .iter()
        .filter_map(|c| c.read_seq.map(|r| (c.id.clone(), r)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use schatter_core::wire::{Channel, ChannelKind};

    fn channel(id: &str, last: i64, read: Option<i64>) -> Channel {
        let json = serde_json::json!({
            "id": id, "name": id, "kind": "text", "last_seq": last, "read_seq": read,
        });
        let c: Channel = serde_json::from_value(json).unwrap();
        assert_eq!(c.kind, ChannelKind::Text);
        c
    }

    fn all(_: &Channel) -> bool {
        true
    }

    #[test]
    fn a_channel_seen_first_is_read_as_far_as_it_goes() {
        let mut s = vec![channel("a", 40, None), channel("b", 3, Some(1))];
        let r = settle(&mut s, &HashMap::new(), &BTreeMap::new(), true, all);
        assert_eq!(s[0].read_seq, Some(40));
        assert_eq!(s[1].read_seq, Some(1));
        assert_eq!(r.tell, vec![("a".to_owned(), 40)]);
        assert_eq!(r.keep, None);
    }

    #[test]
    fn without_read_what_is_kept_here_is_what_was_read() {
        let kept = BTreeMap::from([("a".to_owned(), 12)]);
        let mut s = vec![channel("a", 40, None), channel("b", 7, None)];
        let r = settle(&mut s, &HashMap::new(), &kept, false, all);
        // Not every channel unread again: where it stopped, and for a new
        // one, its end.
        assert_eq!(s[0].read_seq, Some(12));
        assert_eq!(s[1].read_seq, Some(7));
        assert!(r.tell.is_empty());
        assert_eq!(
            r.keep,
            Some(BTreeMap::from([("a".to_owned(), 12), ("b".to_owned(), 7)]))
        );
        // Nothing new: nothing to keep.
        let mut s = vec![channel("a", 40, None)];
        assert_eq!(
            settle(&mut s, &HashMap::new(), &kept, false, all).keep,
            None
        );
    }

    #[test]
    fn a_connection_that_comes_back_keeps_what_was_read_since() {
        let before = HashMap::from([("a".to_owned(), 30)]);
        let mut s = vec![channel("a", 40, Some(20)), channel("b", 5, None)];
        let r = settle(&mut s, &before, &BTreeMap::new(), true, all);
        assert_eq!(s[0].read_seq, Some(30));
        assert_eq!(s[1].read_seq, Some(5));
        assert_eq!(r.tell, vec![("b".to_owned(), 5)]);
    }

    #[test]
    fn a_channel_nobody_writes_in_is_not_told() {
        let mut s = vec![channel("a", 9, None)];
        let r = settle(&mut s, &HashMap::new(), &BTreeMap::new(), true, |_| false);
        assert!(r.tell.is_empty());
        assert_eq!(s[0].read_seq, Some(9));
    }
}
