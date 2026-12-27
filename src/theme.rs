//! VS Code colour themes: interface colours and the rules that colour code.

use crate::{ext, json};
use serde_json::Value;
use std::collections::HashMap;

/// 0xAARRGGBB, not premultiplied.
pub type Color = u32;

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const UNDERLINE: u8 = 4;
pub const STRIKE: u8 = 8;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Style {
    pub fg: Color,
    pub font: u8,
}

struct Rule {
    scope: String,
    /// Scopes that must enclose it, innermost first. True: it has to be the direct parent.
    parents: Vec<(String, bool)>,
    fg: Option<Color>,
    font: Option<u8>,
}

pub struct Theme {
    pub dark: bool,
    pub name: String,
    colors: HashMap<String, Color>,
    rules: Vec<Rule>,
    pub base: Style,
}

pub fn parse_color(s: &str) -> Option<Color> {
    let h = s.trim().strip_prefix('#')?;
    let n = u32::from_str_radix(h, 16).ok()?;
    let x = |v: u32| v * 17;
    Some(match h.len() {
        3 => 0xff000000 | x(n >> 8 & 15) << 16 | x(n >> 4 & 15) << 8 | x(n & 15),
        4 => x(n & 15) << 24 | x(n >> 12 & 15) << 16 | x(n >> 8 & 15) << 8 | x(n >> 4 & 15),
        6 => 0xff000000 | n,
        8 => n << 24 | n >> 8,
        _ => return None,
    })
}

pub fn with_alpha(c: Color, a: u8) -> Color {
    c & 0xffffff | (a as u32) << 24
}

/// Colour `a` laid over the opaque colour `b`.
pub fn over(a: Color, b: Color) -> Color {
    let al = a >> 24;
    let m = |s: u32| ((a >> s & 255) * al + (b >> s & 255) * (255 - al) + 127) / 255;
    0xff000000 | m(16) << 16 | m(8) << 8 | m(0)
}

impl Theme {
    /// Loads a theme file with everything it includes. `custom` is the user's settings.
    pub fn load(entry: Option<&ext::ThemeEntry>, custom: &Value) -> Theme {
        let dark = entry.is_none_or(|e| e.ui != "vs" && e.ui != "hc-light");
        let mut t = Theme { dark, name: entry.map_or(String::new(), |e| e.label.clone()), colors: HashMap::new(), rules: vec![], base: Style { fg: 0, font: 0 } };
        if let Some(e) = entry {
            t.include(&e.path, 0);
        }
        // `"key": value` applies to every theme, `"[Name]": {…}` to one.
        let own = format!("[{}]", t.name);
        if let Some(c) = custom.get("workbench.colorCustomizations") {
            t.add_colors(c);
            t.add_colors(&c[&own]);
        }
        if let Some(c) = custom.get("editor.tokenColorCustomizations") {
            for c in [c, &c[&own]] {
                for (key, scope) in [("comments", "comment"), ("strings", "string"), ("keywords", "keyword"), ("numbers", "constant.numeric"), ("types", "entity.name.type"), ("functions", "entity.name.function"), ("variables", "variable")] {
                    if let Some(color) = c[key].as_str().or(c[key]["foreground"].as_str()) {
                        t.rules.push(Rule { scope: scope.into(), parents: vec![], fg: parse_color(color), font: None });
                    }
                }
                t.add_rules(&c["textMateRules"]);
            }
        }
        // Later rules win between equals, and a stable sort keeps that order.
        t.rules.sort_by_key(|r| {
            let depth = if r.scope.is_empty() { 0 } else { r.scope.split('.').count() };
            (depth, r.parents.len(), r.parents.iter().map(|p| p.0.len()).sum::<usize>())
        });
        let mut base = Style { fg: t.color("editor.foreground"), font: 0 };
        for r in t.rules.iter().filter(|r| r.scope.is_empty()) {
            // The interface colour wins over the token rules' default, as in VS Code.
            if !t.colors.contains_key("editor.foreground") {
                base.fg = r.fg.unwrap_or(base.fg);
            }
        }
        t.base = base;
        t
    }

    fn include(&mut self, path: &str, depth: u8) {
        let Some(v) = ext::read(path).and_then(|b| json::parse_bytes(&b)) else { return };
        if depth > 8 {
            return;
        }
        if let Some(i) = v["include"].as_str() {
            self.include(&ext::join(ext::parent(path), i), depth + 1);
        }
        self.add_colors(&v["colors"]);
        match &v["tokenColors"] {
            Value::String(file) => self.include(&ext::join(ext::parent(path), file), depth + 1),
            rules => self.add_rules(rules),
        }
        self.add_rules(&v["settings"]); // .tmTheme
    }

    fn add_colors(&mut self, v: &Value) {
        for (k, c) in v.as_object().into_iter().flatten() {
            if let Some(c) = c.as_str().and_then(parse_color) {
                self.colors.insert(k.clone(), c);
            }
        }
    }

    fn add_rules(&mut self, v: &Value) {
        for r in v.as_array().into_iter().flatten() {
            let s = &r["settings"];
            let fg = s["foreground"].as_str().and_then(parse_color);
            let font = s["fontStyle"].as_str().map(|f| {
                f.split_whitespace().fold(0, |a, w| {
                    a | match w {
                        "bold" => BOLD,
                        "italic" => ITALIC,
                        "underline" => UNDERLINE,
                        "strikethrough" => STRIKE,
                        _ => 0,
                    }
                })
            });
            let scopes: Vec<String> = match &r["scope"] {
                Value::String(s) => s.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
                Value::Array(a) => a.iter().filter_map(|s| s.as_str()).flat_map(|s| s.split(',')).map(|s| s.trim().to_string()).collect(),
                _ => {
                    if self.colors.is_empty()
                        && let Some(bg) = s["background"].as_str().and_then(parse_color)
                    {
                        self.colors.insert("editor.background".into(), bg);
                    }
                    vec![String::new()]
                }
            };
            for scope in scopes {
                let mut parts = scope.split_whitespace().rev();
                let scope = parts.next().unwrap_or("").to_string();
                let mut parents = vec![];
                let mut direct = false;
                for p in parts {
                    if p == ">" {
                        direct = true;
                    } else {
                        parents.push((p.to_string(), std::mem::take(&mut direct)));
                    }
                }
                self.rules.push(Rule { scope, parents, fg, font });
            }
        }
    }

    /// The style of `scope` inside `parents` (innermost first), whose own style is `outer`.
    pub fn style(&self, scope: &str, parents: &[&str], outer: Style) -> Style {
        let mut out = outer;
        for r in &self.rules {
            if r.scope.is_empty() || !scope_matches(scope, &r.scope) {
                continue;
            }
            let mut above = parents.iter();
            let fits = r.parents.iter().all(|(p, direct)| {
                if *direct { above.next().is_some_and(|s| scope_matches(s, p)) } else { above.any(|s| scope_matches(s, p)) }
            });
            if fits {
                out.fg = r.fg.unwrap_or(out.fg);
                out.font = r.font.unwrap_or(out.font);
            }
        }
        out
    }

    pub fn has(&self, key: &str) -> bool {
        self.colors.contains_key(key)
    }

    /// An interface colour by VS Code's name for it.
    pub fn color(&self, key: &str) -> Color {
        if let Some(c) = self.colors.get(key) {
            return *c;
        }
        let Some((_, dark, light)) = DEFAULTS.iter().find(|d| d.0 == key) else {
            debug_assert!(false, "no default for {key}");
            return if self.dark { 0xffcccccc } else { 0xff333333 };
        };
        let v = if self.dark { dark } else { light };
        match v.strip_prefix('#') {
            Some(_) => parse_color(v).unwrap_or(0),
            None if v.is_empty() => 0,
            None => self.color(v),
        }
    }
}

fn scope_matches(scope: &str, pattern: &str) -> bool {
    scope.strip_prefix(pattern).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// What VS Code uses when a theme says nothing: name, dark, light. A name means "same as that".
#[rustfmt::skip]
const DEFAULTS: &[(&str, &str, &str)] = &[
    ("foreground", "#cccccc", "#616161"),
    ("descriptionForeground", "#ccccccb3", "#717171"),
    ("disabledForeground", "#cccccc80", "#61616180"),
    ("errorForeground", "#f48771", "#a1260d"),
    ("focusBorder", "#007fd4", "#0090f1"),
    ("icon.foreground", "#c5c5c5", "#424242"),
    ("widget.border", "", ""),
    ("widget.shadow", "#0000005c", "#00000029"),
    ("editor.background", "#1e1e1e", "#ffffff"),
    ("editor.foreground", "#bbbbbb", "#333333"),
    ("editorCursor.foreground", "#aeafad", "#000000"),
    ("editor.selectionBackground", "#264f78", "#add6ff"),
    ("editor.inactiveSelectionBackground", "#264f7880", "#add6ff80"),
    ("editor.lineHighlightBackground", "", ""),
    ("editor.lineHighlightBorder", "#282828", "#eeeeee"),
    ("editor.selectionHighlightBackground", "#add6ff40", "#add6ff80"),
    ("editor.wordHighlightBackground", "#575757b8", "#57575740"),
    ("editor.findMatchBackground", "#515c6a", "#a8ac94"),
    ("editor.findMatchHighlightBackground", "#ea5c0055", "#ea5c0055"),
    ("editorLineNumber.foreground", "#858585", "#237893"),
    ("editorLineNumber.activeForeground", "#c6c6c6", "#0b216f"),
    ("editorIndentGuide.background1", "#404040", "#d3d3d3"),
    ("editorIndentGuide.activeBackground1", "#707070", "#939393"),
    ("editorBracketMatch.background", "#0064001a", "#0064001a"),
    ("editorBracketMatch.border", "#888888", "#b9b9b9"),
    ("editorBracketHighlight.foreground1", "#ffd700", "#0431fa"),
    ("editorBracketHighlight.foreground2", "#da70d6", "#319331"),
    ("editorBracketHighlight.foreground3", "#179fff", "#7b3814"),
    ("editorError.foreground", "#f14c4c", "#e51400"),
    ("editorWarning.foreground", "#cca700", "#bf8803"),
    ("editorInfo.foreground", "#3794ff", "#1a85ff"),
    ("editorHint.foreground", "#eeeeeeb3", "#6c6c6c"),
    ("editorRuler.foreground", "#5a5a5a", "#d3d3d3"),
    ("editorGutter.addedBackground", "#487e02", "#48985d"),
    ("editorGutter.modifiedBackground", "#1b81a8", "#2090d3"),
    ("editorGutter.deletedBackground", "editorError.foreground", "editorError.foreground"),
    ("editorWidget.background", "#252526", "#f3f3f3"),
    ("editorWidget.foreground", "foreground", "foreground"),
    ("editorWidget.border", "#454545", "#c8c8c8"),
    ("editorSuggestWidget.background", "editorWidget.background", "editorWidget.background"),
    ("editorSuggestWidget.border", "editorWidget.border", "editorWidget.border"),
    ("editorSuggestWidget.foreground", "editor.foreground", "editor.foreground"),
    ("editorSuggestWidget.selectedBackground", "quickInputList.focusBackground", "quickInputList.focusBackground"),
    ("editorSuggestWidget.highlightForeground", "#2aaaff", "#0066bf"),
    ("editorHoverWidget.background", "editorWidget.background", "editorWidget.background"),
    ("editorHoverWidget.border", "editorWidget.border", "editorWidget.border"),
    ("editorHoverWidget.foreground", "editorWidget.foreground", "editorWidget.foreground"),
    ("editorCodeLens.foreground", "#999999", "#919191"),
    ("editorGroup.border", "#444444", "#e7e7e7"),
    ("editorGroup.dropBackground", "#53595d80", "#2677cb2e"),
    ("editorGroupHeader.tabsBackground", "#252526", "#f3f3f3"),
    ("editorGroupHeader.tabsBorder", "", ""),
    ("tab.activeBackground", "editor.background", "editor.background"),
    ("tab.activeForeground", "#ffffff", "#333333"),
    ("tab.activeBorder", "", ""),
    ("tab.activeBorderTop", "", ""),
    ("tab.inactiveBackground", "#2d2d2d", "#ececec"),
    ("tab.inactiveForeground", "#ffffff80", "#333333b3"),
    ("tab.hoverBackground", "tab.inactiveBackground", "tab.inactiveBackground"),
    ("tab.border", "#252526", "#f3f3f3"),
    ("diffEditor.insertedTextBackground", "#9ccc2c33", "#9ccc2c40"),
    ("diffEditor.removedTextBackground", "#ff000033", "#ff000033"),
    ("diffEditor.insertedLineBackground", "#9bb95533", "#9bb95533"),
    ("diffEditor.removedLineBackground", "#ff000033", "#ff000033"),
    ("merge.currentHeaderBackground", "#367366", "#367366"),
    ("merge.currentContentBackground", "#28403b", "#a4d8cc66"),
    ("merge.incomingHeaderBackground", "#395f8f", "#395f8f"),
    ("merge.incomingContentBackground", "#28384b", "#a4c8f066"),
    ("activityBar.background", "#333333", "#2c2c2c"),
    ("activityBar.foreground", "#ffffff", "#ffffff"),
    ("activityBar.inactiveForeground", "#ffffff66", "#ffffff66"),
    ("activityBar.border", "", ""),
    ("activityBar.activeBorder", "activityBar.foreground", "activityBar.foreground"),
    ("activityBar.activeBackground", "", ""),
    ("activityBarBadge.background", "#007acc", "#007acc"),
    ("activityBarBadge.foreground", "#ffffff", "#ffffff"),
    ("sideBar.background", "#252526", "#f3f3f3"),
    ("sideBar.foreground", "foreground", "foreground"),
    ("sideBar.border", "", ""),
    ("sideBarTitle.foreground", "sideBar.foreground", "sideBar.foreground"),
    ("sideBarSectionHeader.background", "#80808033", "#80808033"),
    ("sideBarSectionHeader.foreground", "sideBar.foreground", "sideBar.foreground"),
    ("sideBarSectionHeader.border", "", ""),
    ("list.activeSelectionBackground", "#04395e", "#0060c0"),
    ("list.activeSelectionForeground", "#ffffff", "#ffffff"),
    ("list.inactiveSelectionBackground", "#37373d", "#e4e6f1"),
    ("list.inactiveSelectionForeground", "sideBar.foreground", "sideBar.foreground"),
    ("list.hoverBackground", "#2a2d2e", "#f0f0f0"),
    ("list.hoverForeground", "sideBar.foreground", "sideBar.foreground"),
    ("list.highlightForeground", "#2aaaff", "#0066bf"),
    ("list.errorForeground", "#f88070", "#b01011"),
    ("list.warningForeground", "#cca700", "#855f00"),
    ("tree.indentGuidesStroke", "#585858", "#a9a9a9"),
    ("input.background", "#3c3c3c", "#ffffff"),
    ("input.foreground", "foreground", "foreground"),
    ("input.border", "", ""),
    ("input.placeholderForeground", "#a6a6a6", "#767676"),
    ("inputOption.activeBackground", "#007fd466", "#0090f133"),
    ("inputOption.activeForeground", "#ffffff", "#000000"),
    ("inputOption.activeBorder", "#007acc", "#007acc"),
    ("button.background", "#0e639c", "#007acc"),
    ("button.foreground", "#ffffff", "#ffffff"),
    ("button.hoverBackground", "#1177bb", "#0062a3"),
    ("button.secondaryBackground", "#3a3d41", "#5f6a79"),
    ("button.secondaryForeground", "#ffffff", "#ffffff"),
    ("badge.background", "#4d4d4d", "#c4c4c4"),
    ("badge.foreground", "#ffffff", "#333333"),
    ("scrollbarSlider.background", "#79797966", "#64646466"),
    ("scrollbarSlider.hoverBackground", "#646464b3", "#646464b3"),
    ("scrollbarSlider.activeBackground", "#bfbfbf66", "#00000099"),
    ("panel.background", "editor.background", "editor.background"),
    ("panel.border", "#80808059", "#80808059"),
    ("panelTitle.activeForeground", "#e7e7e7", "#424242"),
    ("panelTitle.activeBorder", "panelTitle.activeForeground", "panelTitle.activeForeground"),
    ("panelTitle.inactiveForeground", "#e7e7e799", "#424242bf"),
    ("statusBar.background", "#007acc", "#007acc"),
    ("statusBar.foreground", "#ffffff", "#ffffff"),
    ("statusBar.border", "", ""),
    ("statusBar.noFolderBackground", "statusBar.background", "statusBar.background"),
    ("statusBar.noFolderForeground", "statusBar.foreground", "statusBar.foreground"),
    ("statusBarItem.hoverBackground", "#ffffff1f", "#ffffff1f"),
    ("titleBar.activeBackground", "#3c3c3c", "#dddddd"),
    ("titleBar.activeForeground", "#cccccc", "#333333"),
    ("titleBar.inactiveBackground", "titleBar.activeBackground", "titleBar.activeBackground"),
    ("titleBar.inactiveForeground", "#cccccc99", "#33333399"),
    ("titleBar.border", "", ""),
    ("menu.background", "#303031", "#ffffff"),
    ("menu.foreground", "foreground", "foreground"),
    ("menu.selectionBackground", "list.activeSelectionBackground", "list.activeSelectionBackground"),
    ("menu.selectionForeground", "list.activeSelectionForeground", "list.activeSelectionForeground"),
    ("menu.separatorBackground", "#606060", "#d4d4d4"),
    ("menu.border", "editorWidget.border", "editorWidget.border"),
    ("quickInput.background", "#252526", "#f3f3f3"),
    ("quickInput.foreground", "foreground", "foreground"),
    ("quickInputList.focusBackground", "#04395e", "#0060c0"),
    ("quickInputList.focusForeground", "#ffffff", "#ffffff"),
    ("notifications.background", "#252526", "#f3f3f3"),
    ("notifications.foreground", "foreground", "foreground"),
    ("notifications.border", "editorWidget.border", "editorWidget.border"),
    ("textLink.foreground", "#3794ff", "#006ab1"),
    ("gitDecoration.addedResourceForeground", "#81b88b", "#587c0c"),
    ("gitDecoration.modifiedResourceForeground", "#e2c08d", "#895503"),
    ("gitDecoration.deletedResourceForeground", "#c74e39", "#ad0707"),
    ("gitDecoration.untrackedResourceForeground", "#73c991", "#007100"),
    ("gitDecoration.ignoredResourceForeground", "#8c8c8c", "#8e8e90"),
    ("gitDecoration.conflictingResourceForeground", "#e4676b", "#ad0707"),
    ("terminal.background", "panel.background", "panel.background"),
    ("terminal.foreground", "#cccccc", "#333333"),
    ("terminalCursor.foreground", "terminal.foreground", "terminal.foreground"),
    ("terminal.selectionBackground", "editor.selectionBackground", "editor.selectionBackground"),
    ("terminal.ansiBlack", "#000000", "#000000"),
    ("terminal.ansiRed", "#cd3131", "#cd3131"),
    ("terminal.ansiGreen", "#0dbc79", "#107c10"),
    ("terminal.ansiYellow", "#e5e510", "#949800"),
    ("terminal.ansiBlue", "#2472c8", "#0451a5"),
    ("terminal.ansiMagenta", "#bc3fbc", "#bc05bc"),
    ("terminal.ansiCyan", "#11a8cd", "#0598bc"),
    ("terminal.ansiWhite", "#e5e5e5", "#555555"),
    ("terminal.ansiBrightBlack", "#666666", "#666666"),
    ("terminal.ansiBrightRed", "#f14c4c", "#cd3131"),
    ("terminal.ansiBrightGreen", "#23d18b", "#14ce14"),
    ("terminal.ansiBrightYellow", "#f5f543", "#b5ba00"),
    ("terminal.ansiBrightBlue", "#3b8eea", "#0451a5"),
    ("terminal.ansiBrightMagenta", "#d670d6", "#bc05bc"),
    ("terminal.ansiBrightCyan", "#29b8db", "#0598bc"),
    ("terminal.ansiBrightWhite", "#e5e5e5", "#a5a5a5"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(parse_color("#fff"), Some(0xffffffff));
        assert_eq!(parse_color("#11223344"), Some(0x44112233));
        assert_eq!(over(0x80ffffff, 0xff000000), 0xff808080);
    }

    #[test]
    fn specific_rules_win() {
        let mut t = Theme::load(None, &Value::Null);
        t.add_rules(&serde_json::json!([
            {"scope": "string", "settings": {"foreground": "#111111", "fontStyle": "italic"}},
            {"scope": "source.js string.quoted", "settings": {"foreground": "#222222"}},
        ]));
        let base = Style { fg: 1, font: 0 };
        assert_eq!(t.style("string.quoted.double", &["source.js"], base), Style { fg: 0xff222222, font: ITALIC });
        assert_eq!(t.style("string.quoted.double", &["source.c"], base), Style { fg: 0xff111111, font: ITALIC });
        assert_eq!(t.style("stringy", &[], base), base);
    }

    #[test]
    fn every_default_resolves() {
        for dark in [true, false] {
            let t = Theme { dark, name: String::new(), colors: HashMap::new(), rules: vec![], base: Style { fg: 0, font: 0 } };
            for d in DEFAULTS {
                t.color(d.0);
            }
        }
    }
}
