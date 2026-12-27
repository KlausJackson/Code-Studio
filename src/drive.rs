//! Lets a script use the window, for tests. Not in release builds.

use crate::{app::*, gfx::rect};
use serde_json::json;

/// One command per line: `run id`, `key ctrl+p`, `text abc`, `click x y [n]`, `right x y`, `move x y`, `drag x y x y`,
/// `wheel x y n`, `open path`, `shot file`, `state file`.
pub fn script(app: &mut App, s: &str) {
    app.active = true;
    for line in s.lines() {
        let (what, rest) = line.split_once(' ').unwrap_or((line, ""));
        let n: Vec<f32> = rest.split(' ').filter_map(|x| x.parse().ok()).collect();
        let at = |i: usize| n.get(i).copied().unwrap_or(0.0) as i32;
        match what {
            "run" => app.run(rest),
            "text" => rest.chars().for_each(|c| app.text(&c.to_string())),
            "key" => {
                let parts: Vec<&str> = rest.split('+').collect();
                let (mods, key) = parts.split_at(parts.len() - 1);
                let vk = (1..=255u16).find(|v| crate::keys::name(*v, crate::plain_key) == key[0]).unwrap_or(0);
                let has = |m: &str| mods.contains(&m);
                if !app.key(vk, has("ctrl"), has("shift"), has("alt")) && vk == 0x20 {
                    app.text(" ");
                }
            }
            "click" | "ctrlclick" | "altclick" => {
                app.mods = (what == "ctrlclick", false, what == "altclick");
                let (w, h) = app.size;
                app.paint(rect(0, 0, w, h));
                app.mouse_down(at(0), at(1), at(2).max(1) as u32);
                app.mouse_up();
            }
            "drag" => {
                app.mods = Default::default();
                app.mouse_down(at(0), at(1), 1);
                app.mouse_move((at(0) + at(2)) / 2, (at(1) + at(3)) / 2);
                app.mouse_move(at(2), at(3));
                app.mouse_up();
            }
            "right" => app.mouse_right(at(0), at(1)),
            "move" => app.mouse_move(at(0), at(1)),
            "wheel" => {
                app.mods = Default::default();
                app.wheel(at(0), at(1), n.get(2).copied().unwrap_or(0.0), false);
            }
            "js" => crate::web::script(rest),
            "open" => app.open_any(rest.as_ref()),
            "shot" => {
                let (w, h) = app.size;
                let t = std::time::Instant::now();
                app.paint(rect(0, 0, w, h));
                let ms = t.elapsed().as_secs_f32() * 1000.0;
                if let Some(g) = &app.gfx {
                    let _ = g.save_ppm(rest.as_ref());
                }
                let _ = std::fs::write(format!("{rest}.ms"), ms.to_string());
            }
            "state" => {
                let v = json!({
                    "tabs": app.groups.iter().map(|g| g.tabs.iter().map(|t| t.title.clone()).collect::<Vec<_>>()).collect::<Vec<_>>(),
                    "focus": format!("{:?}", app.focus),
                    "text": app.doc().map(|d| d.text.to_string().chars().take(4000).collect::<String>()),
                    "lang": app.doc().map(|d| d.lang.clone()),
                    "dirty": app.doc().is_some_and(|d| d.dirty()),
                    "sels": app.view().map(|v| v.sels.iter().map(|s| (s.anchor, s.head)).collect::<Vec<_>>()),
                    "notes": app.notes.iter().map(|n| n.0.clone()).collect::<Vec<_>>(),
                    "problems": app.doc().map(|d| d.problems.iter().map(|p| p.message.clone()).collect::<Vec<_>>()),
                    "suggest": app.suggest.as_ref().map(|s| s.shown.iter().take(30).map(|x| s.items[x.0].label.clone()).collect::<Vec<_>>()),
                    "tip": app.tip.as_ref().map(|t| t.text.clone()),
                    "palette": app.palette.as_ref().map(|p| p.shown.iter().take(30).map(|x| (p.items[x.0].label.clone(), p.items[x.0].detail.clone())).collect::<Vec<_>>()),
                    "servers": app.clients.iter().map(|c| (c.name.clone(), c.progress.clone())).collect::<Vec<_>>(),
                    "repos": app.repos.iter().map(|r| json!({"root": r.root, "branch": r.branch, "staged": r.staged.len(), "changes": r.changes.len(), "conflicts": r.conflicts.len()})).collect::<Vec<_>>(),
                    "projects": app.projects.iter().map(|p| p.dir.clone()).collect::<Vec<_>>(),
                    "search": (app.search.note.clone(), app.search.files.len()),
                    "market": (app.market_note.clone(), app.market.len()),
                    "terms": app.terms.iter().map(|t| { let mut s: Vec<String> = (0..t.size.rows).map(|r| t.row_text(r).trim_end().to_string()).collect(); while s.last().is_some_and(|l| l.is_empty()) { s.pop(); } (t.title.clone(), t.ended, s) }).collect::<Vec<_>>(),
                    "folders": app.folders, "theme": app.reg.theme.name, "log": app.log.len(), "files": app.files.rows.len(),
                    "webs": app.webs().map(|w| (w.id, w.dirty)).collect::<Vec<_>>(),
                    "caret": app.caret.map(|c| (c.x, c.y)),
                });
                let _ = std::fs::write(rest, v.to_string());
            }
            _ => {}
        }
    }
}
