//! What someone who names the bot asks of it, from the words of their
//! message ("@Tuner pause", "@Tuner play holiday.ogg"). A press of a button
//! and a command, once they exist, end in the same [`Command`].

/// What was asked, before the bot decides whether it may.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Play a file of the channel by (part of) its name, or, with none,
    /// play on after a pause. Files attached to the message are added
    /// whatever the words say.
    Play(Option<String>),
    Pause,
    Skip,
    Stop,
    Queue,
    /// Nothing the bot knows: it says what it does.
    Help,
}

/// Characters of a name looked for.
const MAX_NAME: usize = 255;

/// Reads `content`, leaving out the bot's name (`@name`, as clients write
/// a mention) and any other mention before the words.
pub fn read(content: &str, name: &str) -> Command {
    let mention = format!("@{name}");
    let mut rest = content.trim();
    loop {
        let lower = rest.to_lowercase();
        if lower.starts_with(&mention.to_lowercase()) && rest.is_char_boundary(mention.len()) {
            rest = rest[mention.len()..].trim_start_matches([',', ':']).trim();
        } else if rest.starts_with('@') {
            rest = rest
                .split_once(char::is_whitespace)
                .map_or("", |(_, r)| r)
                .trim();
        } else {
            break;
        }
    }
    let (word, arg) = rest
        .split_once(char::is_whitespace)
        .map_or((rest, ""), |(w, a)| (w, a.trim()));
    let arg = (!arg.is_empty()).then(|| arg.chars().take(MAX_NAME).collect::<String>());
    match word.to_lowercase().as_str() {
        "play" | "resume" | "add" => Command::Play(arg),
        "pause" => Command::Pause,
        "skip" | "next" => Command::Skip,
        "stop" | "leave" => Command::Stop,
        "queue" | "list" => Command::Queue,
        "" => Command::Play(None),
        _ => Command::Help,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_after_the_name() {
        assert_eq!(read("@Tuner pause", "Tuner"), Command::Pause);
        assert_eq!(read("@tuner, SKIP please", "Tuner"), Command::Skip);
        assert_eq!(read("@Tuner Bot stop", "Tuner Bot"), Command::Stop);
        assert_eq!(
            read("@Tuner play Holiday mix.ogg", "Tuner"),
            Command::Play(Some("Holiday mix.ogg".into()))
        );
        assert_eq!(read("@Tuner", "Tuner"), Command::Play(None));
        assert_eq!(read("@Mo @Tuner queue", "Tuner"), Command::Queue);
        assert_eq!(read("@Tuner dance", "Tuner"), Command::Help);
        assert_eq!(read("@Tünér pause", "Tünér"), Command::Pause);
    }
}
