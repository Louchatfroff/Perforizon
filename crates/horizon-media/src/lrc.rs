use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub at: Duration,
    pub text: String,
}

const MAX_LINES: usize = 2000;
const MAX_CHARS: usize = 256;

pub fn parse(lrc: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    for row in lrc.lines() {
        let mut rest = row.trim();
        let mut times = Vec::new();
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let Some(at) = timestamp(tag) else { break };
            times.push(at);
            rest = after;
        }
        for at in times.into_iter().take(MAX_LINES - lines.len()) {
            lines.push(Line {
                at,
                text: rest.trim().chars().take(MAX_CHARS).collect(),
            });
        }
    }
    lines.sort_by_key(|l| l.at);
    lines
}

fn timestamp(tag: &str) -> Option<Duration> {
    let (minutes, seconds) = tag.split_once(':')?;
    let minutes: u32 = minutes.parse().ok()?;
    let seconds: f64 = seconds.parse().ok()?;
    (0.0..60.0)
        .contains(&seconds)
        .then(|| Duration::from_secs(u64::from(minutes) * 60) + Duration::from_secs_f64(seconds))
}

pub fn current(lines: &[Line], position: Duration) -> Option<&Line> {
    lines[..lines.partition_point(|l| l.at <= position)].last()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_timed_lines_and_finds_the_current_one() {
        let lines = parse(
            "[ar:someone]\n[00:12.50] second\r\n[00:01.00][01:02.000]first and last\nplain\n[00:99.00] bad\n[00:20.00]",
        );
        let got: Vec<(u128, &str)> = lines
            .iter()
            .map(|l| (l.at.as_millis(), l.text.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (1_000, "first and last"),
                (12_500, "second"),
                (20_000, ""),
                (62_000, "first and last")
            ]
        );
        let at = |ms| current(&lines, Duration::from_millis(ms)).map(|l| l.text.as_str());
        assert_eq!(at(999), None);
        assert_eq!(at(1_000), Some("first and last"));
        assert_eq!(at(12_499), Some("first and last"));
        assert_eq!(at(12_500), Some("second"));
        assert_eq!(at(600_000), Some("first and last"));
    }

    #[test]
    fn a_hostile_file_stays_small() {
        let lines = parse(&format!(
            "{}{}",
            "[00:01.00]".repeat(10_000),
            "x".repeat(10_000)
        ));
        assert_eq!(lines.len(), MAX_LINES);
        assert_eq!(lines[0].text.len(), MAX_CHARS);
    }
}
