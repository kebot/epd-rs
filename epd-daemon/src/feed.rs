// SPDX-License-Identifier: AGPL-3.0-only
//! The events E-Ink Settings writes, a line each: `<time> WORD ...`. Only what the picture depends on; the rest is the helper's.
/// A line longer than this is not one of theirs.
const LONGEST: usize = 512;

#[derive(Clone, Debug, PartialEq)]
pub enum Event { Window { app: String, page: String, locked: Option<bool> }, Night(bool) }

pub fn event(line: &str) -> Option<Event> {
    let mut words = line.split_ascii_whitespace().skip(1);
    match words.next()? {
        "WINDOW" => {
            let (mut names, mut locked) = (vec![], None);
            for w in words { match w.strip_prefix("keyguard=") { Some(v) => locked = Some(v == "1"), None => names.push(w) } }
            Some(Event::Window { app: names.first()?.to_string(), page: names.get(1).unwrap_or(&"").to_string(), locked })
        }
        "NIGHT" => Some(Event::Night(words.next()? != "0")),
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
    /// What was read there. The last line may still be on its way.
    pub fn add(&mut self, bytes: &[u8]) -> Vec<Event> {
        self.at = self.at.map(|a| a + bytes.len() as u64);
        self.rest.extend(bytes);
        let Some(end) = self.rest.iter().rposition(|b| *b == b'\n') else { return vec![] };
        let lines: Vec<u8> = self.rest.drain(..=end).collect();
        lines.split(|b| *b == b'\n').filter(|l| l.len() < LONGEST).filter_map(|l| event(std::str::from_utf8(l).ok()?)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn window(app: &str, page: &str, locked: Option<bool>) -> Event { Event::Window { app: app.into(), page: page.into(), locked } }
    #[test]
    fn lines() {
        assert_eq!(event("17 WINDOW a.b a.b.Page keyguard=0"), Some(window("a.b", "a.b.Page", Some(false))));
        assert_eq!(event("17 WINDOW a.b keyguard=1"), Some(window("a.b", "", Some(true))));
        assert_eq!(event("17 NIGHT 1"), Some(Event::Night(true)));
        for l in ["", "17", "17 HEARTBEAT", "17 WINDOW", "17 NIGHT"] { assert_eq!(event(l), None, "{l}"); }
    }
    #[test]
    fn a_growing_file() {
        let mut t = Tail::default();
        assert_eq!(t.from(100), None);           // old news
        assert_eq!(t.from(130), Some(100));
        assert_eq!(t.add(b"1 WINDOW a.b"), vec![]);
        assert_eq!(t.from(150), Some(112));
        assert_eq!(t.add(b" P keyguard=0\n2 NI"), vec![window("a.b", "P", Some(false))]);
        assert_eq!(t.from(20), Some(0));         // begun anew
        assert_eq!(t.add(b"3 NIGHT 0\n"), vec![Event::Night(false)]);
        assert_eq!(t.add(&[b'x'; 600]), vec![]);
        assert_eq!(t.add(b"\n4 NIGHT 1\n"), vec![Event::Night(true)]);
    }
}
