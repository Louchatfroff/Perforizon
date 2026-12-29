use std::time::{Duration, SystemTime};

use crate::lrc::{self, Line};

const USER_AGENT: &str = "lyrics-client/1.0";
const DEFAULT_BACKOFF: Duration = Duration::from_secs(60);
const UNREADABLE_BACKOFF: Duration = Duration::from_secs(3600);

pub enum Fetched {
    Lines(Vec<Line>),
    RetryAfter(Duration),
    Failed,
}

pub fn fetch(title: &str, artist: &str, duration: Duration) -> Fetched {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .user_agent(USER_AGENT)
        .https_only(true)
        .build();
    let mut request = agent
        .get(&format!("{}/get", horizon_addresses::LRCLIB_API))
        .query("track_name", title)
        .query("artist_name", artist);
    let seconds = duration.as_secs_f64().round() as u64;
    if (1..=3600).contains(&seconds) {
        request = request.query("duration", &seconds.to_string());
    }
    match request.call() {
        Ok(response) => match response.into_string() {
            Ok(body) => Fetched::Lines(synced(&body)),
            Err(_) => Fetched::Failed,
        },
        Err(ureq::Error::Status(404, _)) => Fetched::Lines(Vec::new()),
        Err(ureq::Error::Status(429 | 503, response)) => {
            Fetched::RetryAfter(backoff(response.header("Retry-After"), SystemTime::now()))
        }
        Err(e) => {
            log::debug!("lyrics: {}", e.kind());
            Fetched::Failed
        }
    }
}

fn backoff(retry_after: Option<&str>, now: SystemTime) -> Duration {
    let Some(value) = retry_after.map(str::trim) else {
        return DEFAULT_BACKOFF;
    };
    let wait = if let Ok(seconds) = value.parse() {
        Duration::from_secs(seconds)
    } else if let Ok(date) = httpdate::parse_http_date(value) {
        date.duration_since(now).unwrap_or_default()
    } else {
        UNREADABLE_BACKOFF
    };
    wait.clamp(Duration::from_secs(5), Duration::from_secs(86_400))
}

fn synced(body: &str) -> Vec<Line> {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["syncedLyrics"].as_str().map(lrc::parse))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_answer_and_the_wait() {
        assert_eq!(synced(r#"{"syncedLyrics":"[00:01.00] a"}"#).len(), 1);
        assert!(synced(r#"{"syncedLyrics":null,"instrumental":true}"#).is_empty());
        assert!(synced("not json").is_empty());
        let date = "Wed, 21 Oct 2026 07:28:00 GMT";
        let at = httpdate::parse_http_date(date).unwrap();
        let secs = Duration::from_secs;
        assert_eq!(backoff(Some("7"), at), secs(7));
        assert_eq!(backoff(Some("0"), at), secs(5));
        assert_eq!(backoff(Some(date), at - secs(7200)), secs(7200));
        assert_eq!(backoff(Some(date), at + secs(7200)), secs(5));
        assert_eq!(backoff(Some("soon"), at), UNREADABLE_BACKOFF);
        assert_eq!(backoff(None, at), DEFAULT_BACKOFF);
    }
}
