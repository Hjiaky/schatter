//! What someone who names the bot asks of it ("@Reel pause", "@Reel play
//! film.mp4", "@Reel back"). A press of a button and a command end in the
//! same action.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Show a file of the channel by (part of) its name, or, with none,
    /// play on after a pause.
    Play(Option<String>),
    Pause,
    /// Thirty seconds back, or on.
    Back,
    On,
    Stop,
    Help,
}

const MAX_NAME: usize = 255;

/// Reads `content`, leaving out the bot's name (`@name`) and any other
/// mention before the words.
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
        "play" | "show" | "resume" => Command::Play(arg),
        "pause" => Command::Pause,
        "back" | "rewind" => Command::Back,
        "on" | "forward" | "ahead" => Command::On,
        "stop" | "leave" => Command::Stop,
        "" => Command::Play(None),
        _ => Command::Help,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_after_the_name() {
        assert_eq!(read("@Reel pause", "Reel"), Command::Pause);
        assert_eq!(read("@reel back", "Reel"), Command::Back);
        assert_eq!(read("@Reel forward", "Reel"), Command::On);
        assert_eq!(
            read("@Reel play Big film.mp4", "Reel"),
            Command::Play(Some("Big film.mp4".into()))
        );
        assert_eq!(read("@Reel", "Reel"), Command::Play(None));
        assert_eq!(read("@Reel dance", "Reel"), Command::Help);
    }
}
