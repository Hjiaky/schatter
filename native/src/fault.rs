//! A window that says what is wrong, for what stops the program before its
//! own window: the identity file that cannot be read. Ending without one
//! leaves a person who started it from a menu with nothing to see; and the
//! file is left as it is, not replaced by a new identity.

use rune::{Cx, El, col, row};

use crate::ui::i18n::{t, tp};
use crate::ui::parts::{self, Kind};
use crate::ui::theme::{self, Look, S3, S4, S5, Theme};

/// What the window is made of.
struct Fault {
    title: String,
    body: String,
    th: Theme,
}

/// The words of the window: what is wrong, what was done about it and what
/// can be, and what the file system said. `language` is the setting, if the
/// settings can be read.
pub fn words(why: &str, language: &str) -> (String, String) {
    crate::ui::i18n::use_language(language);
    (
        t("native.fault.identity.title"),
        tp(
            "native.fault.identity.body",
            &[("why", &crate::ui::cut(why, 400))],
        ),
    )
}

/// Shows the window until it is closed. Does not return what it shows; a
/// window that cannot be made says so on the standard error, as the
/// program would have.
pub fn show(why: String, language: &str) {
    let (title, body) = words(&why, language);
    let th = Theme::new(&Look::default(), true);
    let state = Fault { title, body, th };
    // The state is made by `init`, as the program's own window's is;
    // `AppSpec` wants a plain function too, which is never called.
    let spec = rune::AppSpec::new(
        "Schatter",
        (560.0, 300.0),
        || unreachable!("the window's state is made by `init`"),
        view,
    );
    let app = rune::App::new(spec).args(Vec::new()).init(move || state);
    if let Err(why) = app.try_run() {
        eprintln!("no window: {why}");
    }
}

fn view(s: &Fault, _cx: &mut Cx<Fault>) -> El {
    let th = &s.th;
    theme_root(
        row().w_full().h_full().center().child(
            col()
                .w(480.0)
                .gap(S4)
                .child(parts::words(s.title.clone(), th.text).font(theme::TEXT_L))
                .child(parts::words(s.body.clone(), th.text_2).wrap())
                .child(
                    row().justify_end().pt(S3).pb(S5).child(
                        parts::btn("fault-quit", t("common.close"), Kind::Primary, th)
                            .on_press_tx(|_: &mut Fault, tx| tx.quit()),
                    ),
                ),
        ),
        th,
    )
}

fn theme_root(e: El, th: &Theme) -> El {
    crate::ui::material::root(e, th)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_says_what_is_wrong_in_the_persons_language() {
        let why = "/home/mo/.config/schatter-native/identity.json: permission denied";
        let (title, body) = words(why, "en");
        assert!(!title.is_empty() && !title.contains("native.fault"));
        assert!(body.contains(why), "the reason is in it: {body}");
        assert!(!body.contains('{'), "no placeholder is left: {body}");
        let (german, _) = words(why, "de");
        assert_ne!(title, german);
        crate::ui::i18n::use_language("en");
    }

    #[test]
    fn what_the_file_system_says_is_cut() {
        let (_, body) = words(&"x".repeat(100_000), "en");
        assert!(body.len() < 2_000);
    }
}
