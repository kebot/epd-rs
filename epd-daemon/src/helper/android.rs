// SPDX-License-Identifier: AGPL-3.0-only
//! What Android's own tools print, read into what the helper needs. Text in, values out: tested on any computer.

/// Our accessibility service: the events come from it.
pub const OUR_SERVICE: &str = "com.bookedos.epdsettings/com.bookedos.epdsettings.EinkEventService";

/// What `dumpsys window` says of the front.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Front { /** None: the dump did not say. */ pub locked: Option<bool>, /** The focused window's package and class. */ pub app: Option<(String, String)> }

pub fn window_dump(text: &str) -> Front {
    let lines: Vec<&str> = text.lines().filter(|l| l.contains("mCurrentFocus") || l.contains("isKeyguardShowing=")).take(2).collect();
    let locked = lines.iter().find(|l| l.contains("isKeyguardShowing=")).map(|l| l.contains("isKeyguardShowing=true"));
    let app = lines.iter().find(|l| l.contains("mCurrentFocus")).and_then(|l| {
        let (_, after) = l.split_once(" u0 ")?;
        let end = |s: &str| s.find(['/', '}', ' ']).unwrap_or(s.len());
        let app = &after[..end(after)];
        let class = after[app.len()..].strip_prefix('/').map_or("", |c| &c[..c.find(['}', ' ']).unwrap_or(c.len())]);
        (!app.is_empty()).then(|| (app.to_string(), class.to_string()))
    });
    Front { locked, app }
}

/// `dumpsys uimode`: is Android's dark theme on?
pub fn night(text: &str) -> Option<bool> { text.lines().find(|l| l.contains("mComputedNightMode=")).map(|l| l.contains("mComputedNightMode=true")) }

/// `dumpsys activity recents`: the tasks to close, the home screen's left out.
pub fn recents(text: &str) -> Vec<u32> {
    text.lines().filter(|l| l.contains("Recent #") && !l.contains("type=home")).filter_map(|l| {
        let task = &l[l.find(": Task{")?..];
        let id = &task[task.find('#')? + 1..];
        id[..id.find(|c: char| !c.is_ascii_digit()).unwrap_or(id.len())].parse().ok().filter(|i| *i > 0)
    }).take(96).collect()
}

/// The value after `,key=` up to the next comma, at most `longest` characters.
fn field(s: &str, key: &str, longest: usize) -> String {
    s.find(key).map_or(String::new(), |i| s[i + key.len()..].chars().take_while(|c| *c != ',' && *c != '\n').take(longest).collect())
}

/// The Quick Panel's status row from SystemUI's three dumps: the icons beside the battery, the Do Not Disturb modes that are on, and
/// every tile with its state (0 unavailable, 1 off, 2 on).
pub fn status_bar(icons: &str, zen: &str, tiles: &str) -> String {
    let shown: Vec<&str> = icons.lines().filter(|l| l.contains("visible=true")).filter_map(|l| {
        let a = l.find('(')?; let b = a + l[a..].find(')')?;
        (b - a <= 40).then(|| &l[a + 1..b])
    }).collect();
    let mut out = format!("icons={}\n", shown.join(","));
    let mut seen: Vec<String> = vec![];
    for line in zen.lines() {
        let starts: Vec<usize> = line.match_indices("ZenRule[id=").map(|(i, _)| i).collect();
        for (n, &at) in starts.iter().enumerate() {
            let rule = &line[at..*starts.get(n + 1).unwrap_or(&line.len())];
            if !rule.contains(",state=STATE_TRUE,") || seen.len() >= 16 { continue; }
            let id = field(rule, "ZenRule[id=", 63);
            if seen.contains(&id) { continue; }
            out += &format!("mode={}|{}|{}\n", field(rule, ",name=", 95), field(rule, ",type=", 7), field(rule, ",pkg=", 95));
            seen.push(id);
        }
    }
    for line in tiles.lines() {
        let Some(at) = line.find("State[spec=") else { continue };
        let st = &line[at..];
        let spec = field(st, "State[spec=", 159);
        if !spec.is_empty() { out += &format!("tile={spec}|{}|{}|{}\n", field(st, ",state=", 7), field(st, ",label=", 95), field(st, ",secondaryLabel=", 95)); }
    }
    out
}

/// `settings get secure enabled_accessibility_services` without ours: what to put back so that ours is on and the owner's others stay.
/// None: ours is there, the answer is empty (Android was slow), or it is not one whole line of names; nothing is written then.
pub fn services_with_ours(answer: &str) -> Option<String> {
    let whole = answer.contains('\n');
    let list = &answer[..answer.find(['\r', '\n']).unwrap_or(answer.len())];
    if list.is_empty() || list.contains("epdsettings") { return None; }
    if list == "null" { return Some(OUR_SERVICE.into()); }
    let names = list.bytes().all(|b| b.is_ascii_alphanumeric() || b"._/:$-".contains(&b));
    (whole && names).then(|| format!("{OUR_SERVICE}:{list}"))
}

/// The touch chip's driver says its interrupt is off: the chip sleeps on.
pub fn touch_asleep(drv_irq: &str) -> bool { drv_irq.contains("DISABLED") }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_front_window() {
        let d = "  mFocusedApp=x\n  mCurrentFocus=Window{4c1 u0 com.android.chrome/org.chromium.Main}\n  isKeyguardShowing=false\n  mRotation=ROTATION_0\n";
        assert_eq!(window_dump(d), Front { locked: Some(false), app: Some(("com.android.chrome".into(), "org.chromium.Main".into())) });
        let d = "  mCurrentFocus=Window{9 u0 NotificationShade}\n  isKeyguardShowing=true\n";
        assert_eq!(window_dump(d), Front { locked: Some(true), app: Some(("NotificationShade".into(), String::new())) });
        assert_eq!(window_dump("mCurrentFocus=null\n"), Front { locked: None, app: None });
        assert_eq!(window_dump("Can't find service: window\n"), Front::default());
        assert_eq!(night("  mNightMode=1\n  mComputedNightMode=true\n"), Some(true));
        assert_eq!(night(""), None);
    }
    #[test]
    fn tasks_to_close() {
        let d = "  * Recent #0: Task{a1 #12 type=home A=1000:com.launcher}\n  * Recent #1: Task{b2 #2079 type=standard A=10:org.x}\n  * Recent #2: Task{c3 #7 type=standard}\n  Task{d #9}\n";
        assert_eq!(recents(d), [2079, 7]);
    }
    #[test]
    fn the_status_row() {
        let icons = "  slot (zen) visible=true\n  slot (wifi) visible=false\n  slot (alarm_clock) visible=true\n";
        let zen = "ZenRule[id=a,name=Sleep,pkg=android,type=7,state=STATE_TRUE,x] ZenRule[id=a,name=Sleep,pkg=android,type=7,state=STATE_TRUE,x] ZenRule[id=b,name=Off,state=STATE_FALSE,x]\n";
        let tiles = "  State[spec=wifi,label=Internet,secondaryLabel=Home,state=2,x]\n";
        assert_eq!(status_bar(icons, zen, tiles), "icons=zen,alarm_clock\nmode=Sleep|7|android\ntile=wifi|2|Internet|Home\n");
        assert_eq!(status_bar("", "", ""), "icons=\n");
    }
    #[test]
    fn our_service_comes_back_beside_the_others() {
        assert_eq!(services_with_ours("null\n"), Some(OUR_SERVICE.into()));
        assert_eq!(services_with_ours("a.b/a.b.S$Inner\n").unwrap(), format!("{OUR_SERVICE}:a.b/a.b.S$Inner"));
        assert_eq!(services_with_ours(&format!("{OUR_SERVICE}\n")), None);
        assert_eq!(services_with_ours(""), None);
        assert_eq!(services_with_ours("a.b/a.b.S"), None);             // cut short
        assert_eq!(services_with_ours("a.b/S;reboot\n"), None);
        assert!(touch_asleep("Driver interrupt is DISABLED") && !touch_asleep("ENABLED"));
    }
}
