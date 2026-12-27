// SPDX-License-Identifier: AGPL-3.0-only
//! epd.conf: `name=value` lines, written by E-Ink Settings. Most names are for other tablets or the helper; they are passed over.
use epd_engine::engine::Config;

#[derive(Clone, Debug)]
pub struct Settings {
    pub engine: Config,
    /// The whole screen is cleaned after so many taps; 0 = never.
    pub clean_every: u32,
    pub sleep_picture: bool,
    /// Every update written down in /data/local/tmp/epd-sends.log, for measuring.
    pub trace: bool,
}
impl Default for Settings { fn default() -> Self { Settings { engine: Config::default(), clean_every: 20, sleep_picture: true, trace: false } } }

impl Settings {
    /// Later files win: the owner's epd.override comes last.
    pub fn read<'a>(files: impl IntoIterator<Item = &'a str>) -> Settings {
        let mut s = Settings::default();
        for line in files.into_iter().flat_map(str::lines) {
            let Some((name, value)) = line.trim().split_once('=') else { continue };
            let Ok(value) = value.trim().parse::<i32>() else { continue };
            match name.trim() {
                "stock_gc_taps" => s.clean_every = value.clamp(0, 50) as u32,
                "go103_sleep_pic" => s.sleep_picture = value != 0,
                "send_trace" => s.trace = value != 0,
                name => { s.engine.set(name, value); }
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_what_it_knows() {
        let s = Settings::read(["# a note\nmode=quality\npredict_ms=20\nstock_gc_taps=99\npen_eager=0\nink_w=x\n", "predict_ms = 8\nsend_trace=1"]);
        assert_eq!((s.engine.predict_ms, s.engine.pen_eager, s.clean_every, s.trace, s.sleep_picture), (8, false, 50, true, true));
    }
}
