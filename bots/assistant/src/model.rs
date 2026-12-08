//! Asking a model, and reading its answer as it streams: an
//! OpenAI-compatible chat completion or the Anthropic Messages API, both
//! with `stream: true`. The request carries a system prompt and one
//! message of the user's, and no tools: the model can only write text.
//!
//! Every byte from the endpoint is untrusted. The stream is read with the
//! bounds of [`crate::http`] and [`crate::sse`]; an event that is not what
//! its kind sends is passed over if it is one of a kind not known here,
//! and ends the answer as failed if it is broken. A stream that stops
//! without saying it is done failed too. Nothing here panics.

use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::config::{Kind, Model};
use crate::http;
use crate::sse;

/// What a request asks: who the model is to be, and what it is given.
#[derive(Debug, Clone)]
pub struct Prompt {
    pub system: String,
    pub user: String,
}

/// A piece of what the model sends, as [`spawn`] passes it on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// Text to add to the answer.
    Text(String),
    /// The end; nothing follows.
    End(Ending),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    /// The model said it is done.
    Done,
    /// The model stopped at the length it may write.
    Length,
    /// The model, or a filter before it, declined to answer.
    Declined,
    /// It went wrong, in words fit for the people who asked.
    Failed(String),
}

/// Asks the model in a task of its own; its pieces come on the receiver,
/// the last of them an [`Piece::End`]. Dropping the receiver, or aborting
/// the task, ends the request at once.
pub fn spawn(model: Model, prompt: Prompt) -> (tokio::task::JoinHandle<()>, mpsc::Receiver<Piece>) {
    let (tx, rx) = mpsc::channel(64);
    let task = tokio::spawn(async move {
        let ending = match ask(&model, &prompt, &tx).await {
            Ok(ending) => ending,
            Err(Stop::Gone) => return,
            Err(Stop::Failed(why)) => Ending::Failed(why),
        };
        let _ = tx.send(Piece::End(ending)).await;
    });
    (task, rx)
}

enum Stop {
    /// Whoever asked is gone: nothing more to do.
    Gone,
    Failed(String),
}

fn failed(why: impl Into<String>) -> Stop {
    Stop::Failed(why.into())
}

/// The request's path and body, and its headers.
pub fn request(model: &Model, prompt: &Prompt) -> (String, Vec<u8>, Vec<(String, String)>) {
    let mut headers = Vec::new();
    match model.kind {
        Kind::Openai => {
            let body = json!({
                "model": model.model,
                "stream": true,
                "max_tokens": model.max_tokens,
                "messages": [
                    {"role": "system", "content": prompt.system},
                    {"role": "user", "content": prompt.user},
                ],
            });
            if let Some(key) = &model.key {
                headers.push((
                    "Authorization".to_owned(),
                    format!("Bearer {}", key.expose()),
                ));
            }
            (
                "/chat/completions".to_owned(),
                body.to_string().into_bytes(),
                headers,
            )
        }
        Kind::Anthropic => {
            let mut body = json!({
                "model": model.model,
                "stream": true,
                "max_tokens": model.max_tokens,
                "system": prompt.system,
                "messages": [{"role": "user", "content": prompt.user}],
            });
            if let Some(effort) = &model.effort {
                body["output_config"] = json!({"effort": effort});
            }
            if let Some(key) = &model.key {
                headers.push(("x-api-key".to_owned(), key.expose().to_owned()));
            }
            headers.push((
                "anthropic-version".to_owned(),
                model.anthropic_version.clone(),
            ));
            (
                "/v1/messages".to_owned(),
                body.to_string().into_bytes(),
                headers,
            )
        }
    }
}

async fn ask(model: &Model, prompt: &Prompt, tx: &mpsc::Sender<Piece>) -> Result<Ending, Stop> {
    let (path, body, headers) = request(model, prompt);
    let headers: Vec<(&str, &str)> = headers
        .iter()
        .map(|(n, v)| (n.as_str(), v.as_str()))
        .collect();
    let times = http::Times {
        connect: model.connect,
        head: model.first_word,
        idle: model.idle,
        total: model.total,
    };
    let mut response = http::post(
        &model.url,
        &path,
        &headers,
        &body,
        times,
        model.max_stream_bytes,
    )
    .await
    .map_err(|e| {
        eprintln!("the model's endpoint: {e}");
        failed(match e {
            http::Error::Timeout => "The model did not answer in time.",
            _ => "The model could not be reached.",
        })
    })?;
    if !response.ok() {
        let status = response.status;
        // What it says goes to the log only: an endpoint may repeat part
        // of a key in it, and a channel is no place for that.
        let mut said = Vec::new();
        while said.len() < 4096 {
            match response.chunk().await {
                Ok(Some(c)) => said.extend(c),
                _ => break,
            }
        }
        let mut said = String::from_utf8_lossy(&said).into_owned();
        if let Some(key) = &model.key {
            said = said.replace(key.expose(), "<key>");
        }
        eprintln!(
            "the model's endpoint answered {status}: {}",
            crate::text::plain(&said, 300)
        );
        return Err(failed(match status {
            401 | 403 => format!("The model's endpoint refused the key ({status})."),
            404 => "The model's endpoint does not know this model or address (404).".to_owned(),
            429 => "The model's endpoint is busy or out of credit (429).".to_owned(),
            500..=599 => format!("The model's endpoint failed ({status})."),
            _ => format!("The model's endpoint refused the request ({status})."),
        }));
    }
    if response.content_type.as_deref() != Some("text/event-stream") {
        return Err(failed("The model's endpoint sent no stream."));
    }
    let mut reader = sse::Reader::new();
    let mut parser = Parser::new(model.kind);
    loop {
        let bytes = match response.chunk().await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                return Ok(parser.finish().unwrap_or_else(|| {
                    Ending::Failed("The model's answer broke off.".to_owned())
                }));
            }
            Err(http::Error::Timeout) => {
                return Err(failed("The model stopped sending in the middle."));
            }
            Err(http::Error::Broken("a body longer than allowed")) => {
                return Err(failed("The model sent more than an answer may be."));
            }
            Err(e) => {
                eprintln!("the model's stream: {e}");
                return Err(failed("The model's answer broke off."));
            }
        };
        let events = reader.feed(&bytes).map_err(|why| {
            eprintln!("the model's stream: {why}");
            failed("The model sent a broken stream.")
        })?;
        for event in events {
            match parser.event(&event) {
                Step::Text(text) => {
                    if !text.is_empty() && tx.send(Piece::Text(text)).await.is_err() {
                        return Err(Stop::Gone);
                    }
                }
                Step::Nothing => {}
                Step::End(ending) => return Ok(ending),
            }
        }
    }
}

/// What one event means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Text(String),
    Nothing,
    End(Ending),
}

/// Reads the events of one kind of stream.
#[derive(Debug)]
pub struct Parser {
    kind: Kind,
    /// Anthropic: the index of every content block that is text, as
    /// `content_block_start` said. At most [`MAX_BLOCKS`].
    text_blocks: Vec<u64>,
    /// How it stopped, as said before the end (`finish_reason`,
    /// `stop_reason`).
    stopped: Option<Ending>,
    /// Anthropic: whether `message_start` came.
    started: bool,
}

/// Content blocks remembered as text; more is a broken stream.
const MAX_BLOCKS: usize = 256;

/// What an error event says in public: its type, if it is a name and
/// nothing else, never its message (which may repeat what was sent).
fn declined_or_failed(what: &str) -> String {
    if !what.is_empty()
        && what.len() <= 40
        && what.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    {
        format!("The model's endpoint reported an error ({what}).")
    } else {
        "The model's endpoint reported an error.".to_owned()
    }
}

impl Parser {
    pub fn new(kind: Kind) -> Self {
        Parser {
            kind,
            text_blocks: Vec::new(),
            stopped: None,
            started: false,
        }
    }

    /// How the stream ended, if it ended at its own end without the event
    /// that says so; `None` if nothing said it was done.
    pub fn finish(&self) -> Option<Ending> {
        match self.kind {
            // Some servers close without `[DONE]` after a finish reason.
            Kind::Openai => self.stopped.clone(),
            Kind::Anthropic => None,
        }
    }

    pub fn event(&mut self, event: &sse::Event) -> Step {
        match self.kind {
            Kind::Openai => self.openai(event),
            Kind::Anthropic => self.anthropic(event),
        }
    }

    fn openai(&mut self, event: &sse::Event) -> Step {
        let data = event.data.trim();
        if data == "[DONE]" {
            return Step::End(self.stopped.clone().unwrap_or(Ending::Done));
        }
        if data.is_empty() {
            return Step::Nothing;
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            return Step::End(Ending::Failed("The model sent a broken stream.".to_owned()));
        };
        if let Some(error) = value.get("error") {
            let said = error
                .get("message")
                .and_then(Value::as_str)
                .or_else(|| error.as_str())
                .unwrap_or("unknown");
            eprintln!("the model's stream said: {}", crate::text::plain(said, 300));
            return Step::End(Ending::Failed(
                "The model's endpoint reported an error.".to_owned(),
            ));
        }
        let Some(choice) = value
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|c| c.first())
        else {
            // A chunk of usage alone, and the like.
            return Step::Nothing;
        };
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            self.stopped = Some(match reason {
                "length" => Ending::Length,
                "content_filter" => Ending::Declined,
                _ => Ending::Done,
            });
        }
        match choice.get("delta").and_then(|d| d.get("content")) {
            Some(Value::String(text)) => Step::Text(text.clone()),
            None | Some(Value::Null) => Step::Nothing,
            Some(_) => Step::End(Ending::Failed("The model sent a broken stream.".to_owned())),
        }
    }

    fn anthropic(&mut self, event: &sse::Event) -> Step {
        let broken = || Step::End(Ending::Failed("The model sent a broken stream.".to_owned()));
        let Ok(value) = serde_json::from_str::<Value>(&event.data) else {
            return broken();
        };
        let Some(kind) = value.get("type").and_then(Value::as_str) else {
            return broken();
        };
        match kind {
            "message_start" => {
                self.started = true;
                Step::Nothing
            }
            "ping" => Step::Nothing,
            "error" => {
                let error = value.get("error");
                let what = error
                    .and_then(|e| e.get("type"))
                    .and_then(Value::as_str)
                    .unwrap_or("error");
                let said = error
                    .and_then(|e| e.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                eprintln!(
                    "the model's stream said: {}: {}",
                    crate::text::plain(what, 60),
                    crate::text::plain(said, 300)
                );
                let why = if what == "overloaded_error" {
                    "The model's endpoint is overloaded; try again later.".to_owned()
                } else {
                    declined_or_failed(what)
                };
                Step::End(Ending::Failed(why))
            }
            _ if !self.started => broken(),
            "content_block_start" => {
                let index = value.get("index").and_then(Value::as_u64);
                let is_text = value
                    .get("content_block")
                    .and_then(|b| b.get("type"))
                    .and_then(Value::as_str)
                    == Some("text");
                match index {
                    None => broken(),
                    Some(i) if is_text => {
                        if self.text_blocks.len() >= MAX_BLOCKS {
                            return broken();
                        }
                        self.text_blocks.push(i);
                        Step::Nothing
                    }
                    Some(_) => Step::Nothing,
                }
            }
            "content_block_delta" => {
                let index = value.get("index").and_then(Value::as_u64);
                let delta = value.get("delta");
                let is_text =
                    delta.and_then(|d| d.get("type")).and_then(Value::as_str) == Some("text_delta");
                match index {
                    None => broken(),
                    // Thinking, and whatever else a model writes beside
                    // its text, is not part of the answer.
                    Some(_) if !is_text => Step::Nothing,
                    Some(i) if !self.text_blocks.contains(&i) => broken(),
                    Some(_) => match delta.and_then(|d| d.get("text")) {
                        Some(Value::String(t)) => Step::Text(t.clone()),
                        _ => broken(),
                    },
                }
            }
            "message_delta" => {
                if let Some(reason) = value
                    .get("delta")
                    .and_then(|d| d.get("stop_reason"))
                    .and_then(Value::as_str)
                {
                    self.stopped = Some(match reason {
                        "max_tokens" => Ending::Length,
                        "refusal" => Ending::Declined,
                        _ => Ending::Done,
                    });
                }
                Step::Nothing
            }
            "message_stop" => Step::End(self.stopped.clone().unwrap_or(Ending::Done)),
            // Blocks ending, and kinds that came after this was written.
            _ => Step::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// Runs a whole recorded stream through the reader and the parser:
    /// the text, and how it ended (`None`: it ran out without an end).
    fn run(kind: Kind, stream: &str) -> (String, Option<Ending>) {
        let mut reader = sse::Reader::new();
        let mut parser = Parser::new(kind);
        let mut text = String::new();
        for event in reader.feed(stream.as_bytes()).unwrap() {
            match parser.event(&event) {
                Step::Text(t) => text.push_str(&t),
                Step::Nothing => {}
                Step::End(e) => return (text, Some(e)),
            }
        }
        (text, parser.finish())
    }

    /// As the Messages API streams it (the reference's example, with
    /// thinking before the text, as adaptive thinking sends it).
    const ANTHROPIC: &str = "event: message_start\n\
data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"type\":\"message\",\"role\":\"assistant\",\"content\":[],\"stop_reason\":null,\"usage\":{\"input_tokens\":25,\"output_tokens\":1}}}\n\n\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"secret\"}}\n\n\
event: content_block_stop\n\
data: {\"type\":\"content_block_stop\",\"index\":0}\n\n\
event: ping\n\
data: {\"type\": \"ping\"}\n\n\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\" there\"}}\n\n\
event: content_block_stop\n\
data: {\"type\":\"content_block_stop\",\"index\":1}\n\n\
event: message_delta\n\
data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\",\"stop_sequence\":null},\"usage\":{\"output_tokens\":12}}\n\n\
event: message_stop\n\
data: {\"type\":\"message_stop\"}\n\n";

    const OPENAI: &str = "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\"},\"finish_reason\":null}]}\n\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"reasoning_content\":\"hm\"},\"finish_reason\":null}]}\n\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hello\"},\"finish_reason\":null}]}\n\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" there\"},\"finish_reason\":null}]}\n\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: {\"id\":\"c1\",\"choices\":[],\"usage\":{\"prompt_tokens\":9}}\n\n\
data: [DONE]\n\n";

    #[test]
    fn recorded_streams_give_their_text_and_end_done() {
        assert_eq!(
            run(Kind::Anthropic, ANTHROPIC),
            ("Hello there".to_owned(), Some(Ending::Done))
        );
        assert_eq!(
            run(Kind::Openai, OPENAI),
            ("Hello there".to_owned(), Some(Ending::Done))
        );
    }

    #[test]
    fn how_a_model_stopped_is_kept() {
        let s = ANTHROPIC.replace("end_turn", "max_tokens");
        assert_eq!(run(Kind::Anthropic, &s).1, Some(Ending::Length));
        let s = ANTHROPIC.replace("end_turn", "refusal");
        assert_eq!(run(Kind::Anthropic, &s).1, Some(Ending::Declined));
        let s = OPENAI.replace("\"stop\"", "\"length\"");
        assert_eq!(run(Kind::Openai, &s).1, Some(Ending::Length));
        let s = OPENAI.replace("\"stop\"", "\"content_filter\"");
        assert_eq!(run(Kind::Openai, &s).1, Some(Ending::Declined));
        // A finish reason without `[DONE]`: done at the end of the body.
        let s = OPENAI.replace("data: [DONE]\n\n", "");
        assert_eq!(run(Kind::Openai, &s).1, Some(Ending::Done));
    }

    #[test]
    fn a_stream_cut_short_has_no_end() {
        let cut = ANTHROPIC.split("event: message_delta").next().unwrap();
        assert_eq!(run(Kind::Anthropic, cut), ("Hello there".to_owned(), None));
        let cut = OPENAI.split("\"finish_reason\":\"stop\"").next().unwrap();
        assert_eq!(run(Kind::Openai, cut).1, None);
    }

    #[test]
    fn hostile_and_broken_streams_end_as_failed() {
        let failed = |e: &Option<Ending>| matches!(e, Some(Ending::Failed(_)));
        // Anthropic: not JSON; no type; text before message_start; a delta
        // for a block that was never started; text that is no string; an
        // index that is no number; an error event.
        for bad in [
            "data: {not json\n\n".to_owned(),
            "data: {\"a\":1}\n\n".to_owned(),
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"x\"}}\n\n".to_owned(),
            ANTHROPIC.replace("\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}", "\"index\":7,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}"),
            ANTHROPIC.replace("\"text\":\"Hello\"", "\"text\":5"),
            ANTHROPIC.replace("\"index\":1,\"content_block\"", "\"index\":\"one\",\"content_block\""),
            "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n".to_owned(),
        ] {
            assert!(failed(&run(Kind::Anthropic, &bad).1), "{bad}");
        }
        // Thousands of text blocks: bounded.
        let mut many = String::from("data: {\"type\":\"message_start\",\"message\":{}}\n\n");
        for i in 0..1000 {
            many.push_str(&format!(
                "data: {{\"type\":\"content_block_start\",\"index\":{i},\"content_block\":{{\"type\":\"text\",\"text\":\"\"}}}}\n\n"
            ));
        }
        assert!(failed(&run(Kind::Anthropic, &many).1));
        // OpenAI: not JSON; content that is no string; an error object.
        for bad in [
            "data: [DONE\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":[1,2]}}]}\n\n",
            "data: {\"error\":{\"message\":\"model not loaded\"}}\n\n",
        ] {
            assert!(failed(&run(Kind::Openai, bad).1), "{bad}");
        }
        // Unknown kinds of event are passed over.
        let s = ANTHROPIC.replace(
            "event: ping\n",
            "event: future\ndata: {\"type\":\"something_new\"}\n\nevent: ping\n",
        );
        assert_eq!(
            run(Kind::Anthropic, &s),
            ("Hello there".to_owned(), Some(Ending::Done))
        );
    }

    #[test]
    fn requests_carry_no_tools_and_the_key_only_in_its_header() {
        let model = crate::config::Config::from_text(
            "[model]\nkind = \"openai\"\nurl = \"http://127.0.0.1:1/v1\"\nmodel = \"m\"\nmax_tokens = 99\n",
        )
        .unwrap()
        .model
        .unwrap();
        let prompt = Prompt {
            system: "sys".into(),
            user: "usr".into(),
        };
        let (path, body, headers) = request(&model, &prompt);
        assert_eq!(path, "/chat/completions");
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["stream"], true);
        assert_eq!(body["max_tokens"], 99);
        assert!(body.get("tools").is_none());
        assert_eq!(body["messages"][0]["role"], "system");
        assert!(headers.is_empty());
    }
}
