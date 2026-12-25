//! What a person sees of a running build: every line of the log, or one line
//! that changes, with the last lines kept in case the build fails.

use koval_client::text::one_line;
use koval_client::word;
use std::collections::VecDeque;
use std::time::Duration;

/// Lines shown when a build that was followed in one line fails.
const TAIL: usize = 30;

pub struct Live {
    bar: Option<indicatif::ProgressBar>,
    tail: VecDeque<String>,
}

impl Live {
    /// Every line is printed by the caller.
    pub fn lines() -> Live {
        Live { bar: None, tail: VecDeque::new() }
    }

    /// One changing line on stderr.
    pub fn one_line() -> Live {
        let bar = indicatif::ProgressBar::new_spinner();
        if let Ok(style) = indicatif::ProgressStyle::with_template("{spinner} {elapsed} {wide_msg}") {
            bar.set_style(style);
        }
        bar.enable_steady_tick(Duration::from_millis(120));
        Live { bar: Some(bar), tail: VecDeque::new() }
    }

    pub fn is_one_line(&self) -> bool {
        self.bar.is_some()
    }

    /// Writes a line of its own to stderr, above the changing one.
    pub fn say(&self, line: &str) {
        match &self.bar {
            Some(bar) => bar.suspend(|| eprintln!("{line}")),
            None => eprintln!("{line}"),
        }
    }

    pub fn state(&self, state: &str) {
        if let Some(bar) = &self.bar {
            bar.set_message(state.to_string());
        }
    }

    pub fn log(&mut self, lines: &[String]) {
        for l in lines {
            if self.tail.len() == TAIL {
                self.tail.pop_front();
            }
            self.tail.push_back(l.clone());
        }
        if let Some(last) = lines.iter().rev().map(|l| one_line(l)).find(|l| !l.trim().is_empty()) {
            self.state(&format!("{}: {}", word!("building"), last.trim()));
        }
    }

    /// The log starts again from its first line.
    pub fn restart(&mut self) {
        self.tail.clear();
    }

    /// Ends the changing line; the last lines of the log.
    pub fn finish(&mut self) -> Vec<String> {
        if let Some(bar) = self.bar.take() {
            bar.finish_and_clear();
        }
        self.tail.drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_lines_are_kept_for_a_failure() {
        let mut live = Live::one_line();
        live.log(&["old".to_string()]);
        live.restart();
        live.log(&(0..100).map(|n| n.to_string()).collect::<Vec<_>>());
        let tail = live.finish();
        assert_eq!((tail.len(), tail[0].as_str(), tail[TAIL - 1].as_str()), (TAIL, "70", "99"));
        assert!(!live.is_one_line() && live.finish().is_empty());
    }
}
