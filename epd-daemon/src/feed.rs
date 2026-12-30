// SPDX-License-Identifier: AGPL-3.0-only
//! The events E-Ink Settings writes, a line each: `<time> WORD ...`. `event` reads the window in front and the night light, for the
//! display and the helper both; the helper reads the rest (`helper::ask`).
/// A line longer than this is not one of theirs.
const LONGEST: usize = 512;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// `app` is empty and `page` None when the line tells only of the lock; `page` is None too when a lock is told without a page.
    Window { app: String, page: Option<String>, locked: Option<bool> },
    Night(bool),
}

pub fn event(line: &str) -> Option<Event> {
    let mut words = line.split_ascii_whitespace().skip(1);
    match words.next()? {
        "WINDOW" => {
            let words: Vec<&str> = words.collect();
            let locked = words.iter().find_map(|w| w.strip_prefix("keyguard=")).map(|v| v.starts_with('1'));
            let app = *words.first()?;
            if app.starts_with("keyguard=") { return Some(Event::Window { app: String::new(), page: None, locked }); }
            let page = match words.get(1) { Some(p) if p.starts_with("keyguard=") => None, Some(p) => Some(p.to_string()), None => Some(String::new()) };
            Some(Event::Window { app: app.into(), page, locked })
        }
        "NIGHT" => Some(Event::Night(words.next()?.parse::<i64>().is_ok_and(|n| n != 0))),
        _ => None,
    }
}

/// Follows a file that grows. What was in it before is old news.
#[derive(Default)]
pub struct Tail { at: Option<u64>, rest: Vec<u8> }
impl Tail {
    /// From where to read, if there is something new. A shorter file was begun anew.
    pub fn from(&mut self, len: u64) -> Option<u64> {
        let at = *self.at.get_or_insert(len);
        if len < at { self.at = Some(0); self.rest.clear(); }
        self.at.filter(|a| *a < len)
    }
    /// What was read there, as whole lines. The last line may still be on its way.
    pub fn add(&mut self, bytes: &[u8]) -> Vec<String> {
        self.at = self.at.map(|a| a + bytes.len() as u64);
        self.rest.extend(bytes);
        let Some(end) = self.rest.iter().rposition(|b| *b == b'\n') else { return vec![] };
        let lines: Vec<u8> = self.rest.drain(..=end).collect();
        lines.split(|b| *b == b'\n').filter(|l| !l.is_empty() && l.len() < LONGEST).filter_map(|l| Some(std::str::from_utf8(l).ok()?.to_string())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn window(app: &str, page: Option<&str>, locked: Option<bool>) -> Event { Event::Window { app: app.into(), page: page.map(Into::into), locked } }
    #[test]
    fn lines() {
        assert_eq!(event("17 WINDOW a.b a.b.Page keyguard=0"), Some(window("a.b", Some("a.b.Page"), Some(false))));
        assert_eq!(event("17 WINDOW a.b keyguard=1"), Some(window("a.b", None, Some(true))));
        assert_eq!(event("17 WINDOW keyguard=1"), Some(window("", None, Some(true))), "only the lock");
        assert_eq!(event("17 WINDOW a.b"), Some(window("a.b", Some(""), None)));
        assert_eq!(event("17 NIGHT 0"), Some(Event::Night(false)));
        assert_eq!(event("17 NIGHT 1"), Some(Event::Night(true)));
        for l in ["", "17", "17 HEARTBEAT", "17 WINDOW", "17 NIGHT"] { assert_eq!(event(l), None, "{l}"); }
    }
    #[test]
    fn a_growing_file() {
        let mut t = Tail::default();
        assert_eq!(t.from(100), None);           // old news
        assert_eq!(t.from(130), Some(100));
        let none: Vec<String> = vec![];
        assert_eq!(t.add(b"1 WINDOW a.b"), none);
        assert_eq!(t.from(150), Some(112));
        assert_eq!(t.add(b" P keyguard=0\n2 NI"), ["1 WINDOW a.b P keyguard=0"]);
        assert_eq!(event("1 WINDOW a.b P keyguard=0"), Some(window("a.b", Some("P"), Some(false))));
        assert_eq!(t.from(20), Some(0));         // begun anew
        assert_eq!(t.add(b"3 NIGHT 0\n"), ["3 NIGHT 0"]);
        assert_eq!(t.add(&[b'x'; 600]), none);
        assert_eq!(t.add(b"\n4 NIGHT 1\n\n"), ["4 NIGHT 1"]);
    }
}
