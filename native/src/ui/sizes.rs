//! In which size a watched picture comes (`SizeChoice.svelte`,
//! `SizeNote.svelte`): the button that opens the choice, where a picture
//! comes in several, and the words over one that is smaller than its place.

use rune::El;
use schatter_core::layers::Choice;

use super::i18n::{t, tp};
use super::parts::{self, Named, small};
use super::theme::*;
use super::{Client, Menu, MenuKind};
use crate::net::{Cmd, SizeSeen, Why};

pub(super) const CHOICES: [(Choice, &str); 3] = [
    (Choice::Auto, "voice.size.auto"),
    (Choice::Large, "voice.size.large"),
    (Choice::Small, "voice.size.small"),
];

/// Over a picture that is the small one although there is room for more:
/// that it is, and on hover why.
pub(super) fn note(seen: SizeSeen, key: &str, name: &str, th: &Theme) -> Option<El> {
    let (words, tip) = match seen.why? {
        Why::Line => (t("voice.size.line"), t("voice.size.lineTip")),
        Why::Sender => (
            t("voice.size.sender"),
            tp("voice.size.senderTip", &[("name", name)]),
        ),
    };
    Some(
        el_note(th)
            .key(format!("size-note-{key}"))
            .help(tip)
            .child(small(words, th.on_media).truncate()),
    )
}

fn el_note(th: &Theme) -> El {
    rune::row()
        .px(S2)
        .py(S1)
        .radius(RADIUS_S)
        .fill(th.media_scrim)
}

impl Client {
    pub(super) fn size_seen(&self, key: &str) -> SizeSeen {
        self.sizes.get(key).copied().unwrap_or_default()
    }

    /// The button of the choice; `None` where there is nothing to choose.
    pub(super) fn size_button(&self, key: &str, name: &str) -> Option<El> {
        let seen = self.size_seen(key);
        let th = &self.th;
        let k = key.to_owned();
        seen.several.then(|| {
            parts::icon_btn_c(format!("size-{key}"), "sliders", th.on_media, th)
                .fill(th.media_scrim)
                .named(tp("voice.size.label", &[("name", name)]))
                .checked(seen.choice != Choice::Auto)
                .on_press(move |s: &mut Client| {
                    // Pressed while its menu is open: that closes it.
                    let open = matches!(&s.menu, Some(Menu { kind: MenuKind::Size(open), .. }) if *open == k);
                    s.menu = (!open && !s.menu_pressed_away).then(|| Menu {
                        at: None,
                        kind: MenuKind::Size(k.clone()),
                    });
                })
        })
    }

    pub(super) fn size_menu(&self, key: &str) -> Vec<El> {
        let th = &self.th;
        let now = self.size_seen(key).choice;
        let entry = |(choice, words): (Choice, &'static str)| {
            let k = key.to_owned();
            let mark = if choice == now { "check" } else { "" };
            parts::menu_item(format!("size-{choice:?}"), Some(mark), t(words), false, th)
                .role("menuitemradio")
                .checked(choice == now)
                .on_press(move |s: &mut Client| {
                    s.menu = None;
                    s.choose_size(&k, choice);
                })
        };
        CHOICES.into_iter().map(entry).collect()
    }

    pub(super) fn choose_size(&mut self, key: &str, choice: Choice) {
        // Shown at once; the net thread says the rest.
        if let Some(seen) = self.sizes.get_mut(key) {
            seen.choice = choice;
        }
        let key = key.to_owned();
        self.send(Cmd::Size { key, choice });
    }
}
