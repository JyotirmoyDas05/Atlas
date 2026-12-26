//! Native application discovery via `shell:AppsFolder` (Windows) or XDG `.desktop` entries (Unix).

use crate::platform::icons::scan_shell_apps_fast;

#[derive(Clone)]
pub struct AppEntry {
    pub name: String,
    pub launch_target: String,
    pub file_path: Option<String>,
    pub category: String,
    pub icon_key: String,
    pub priority: i32,
}

fn default_priority(name: &str, category: &str) -> i32 {
    let n = name.to_ascii_lowercase();
    if n.contains("visual studio code") || n == "cursor" || n.contains("antigravity") || n.contains("t3 code") {
        return 100;
    }
    if n.contains("terminal") || n == "ghostty" || n == "wezterm" {
        return 95;
    }
    if n.contains("brave") || n.contains("chrome") || n.contains("firefox") || n.contains("zen") || n.contains("edge") {
        return 90;
    }
    if n.contains("file explorer") || n == "settings" || n.contains("spotify") || n.contains("discord") {
        return 85;
    }
    if n.contains("after effects") || n.contains("photoshop") || n.contains("figma") || n.contains("blender") || n.contains("android studio") {
        return 80;
    }
    if n.contains("notepad") || n.contains("powershell") || n.contains("git bash") || n.contains("task manager") {
        return 70;
    }
    if n.contains("verifier")
        || n.contains("administrative")
        || n.contains("redistributable")
        || n.contains("module docs")
        || n.contains("recovery")
        || n.contains("character map")
    {
        return -50;
    }
    match category {
        "Developer" => 50,
        "Browser" => 45,
        "Design" => 40,
        "System" => 25,
        _ => 10,
    }
}

pub fn scan_installed_apps() -> Vec<AppEntry> {
    let mut apps: Vec<AppEntry> = scan_shell_apps_fast()
        .into_iter()
        .map(|r| {
            let priority = default_priority(&r.name, &r.category);
            let icon_key = format!("app:{}", r.launch_target);
            AppEntry {
                name: r.name,
                launch_target: r.launch_target,
                file_path: r.file_path,
                category: r.category,
                icon_key,
                priority,
            }
        })
        .collect();

    apps.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    apps
}

#[cfg(unix)]
fn parse_desktop_entry_name(path: &std::path::Path) -> Option<Option<String>> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut name: Option<String> = None;
    let mut app_type: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_entry = trimmed == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            match k.trim() {
                "Name" if name.is_none() => name = Some(v.trim().to_string()),
                "Type" => app_type = Some(v.trim().to_string()),
                "NoDisplay" | "Hidden" if v.trim().eq_ignore_ascii_case("true") => {
                    return None;
                }
                _ => {}
            }
        }
    }
    if let Some(t) = app_type
        && t != "Application"
    {
        return None;
    }
    Some(name)
}

/// Scans additional user-configured Applications Search Scope directories for
/// `.exe`/`.lnk` (Windows) or `.desktop`/executable files (Unix).
pub fn scan_extra_app_scopes(scopes: &[String]) -> Vec<AppEntry> {
    let mut found = Vec::new();
    for dir in scopes {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            #[cfg(windows)]
            let name = {
                if !ext.eq_ignore_ascii_case("exe") && !ext.eq_ignore_ascii_case("lnk") {
                    continue;
                }
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("App")
                    .to_string()
            };
            #[cfg(unix)]
            let name = {
                use std::os::unix::fs::PermissionsExt as _;
                if ext.eq_ignore_ascii_case("desktop") {
                    let Some(parsed_name) = parse_desktop_entry_name(&path) else {
                        continue;
                    };
                    parsed_name
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| {
                            path.file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("App")
                                .to_string()
                        })
                } else {
                    let is_exec = std::fs::metadata(&path)
                        .is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
                    if !is_exec {
                        continue;
                    }
                    path.file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("App")
                        .to_string()
                }
            };
            #[cfg(not(any(windows, unix)))]
            let name = {
                let _ = ext;
                continue;
            };
            let target = path.to_string_lossy().into_owned();
            let icon_key = format!("app:{target}");
            let priority = default_priority(&name, "Application");
            found.push(AppEntry {
                name,
                launch_target: target.clone(),
                file_path: Some(target),
                category: "Application".into(),
                icon_key,
                priority,
            });
        }
    }
    found
}

/// Case-insensitive fuzzy/subsequence match score (higher is better).
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let c = candidate.to_ascii_lowercase();
    if c == q {
        return Some(1000);
    }
    if c.starts_with(&q) {
        return Some(800 - (c.len() as i32 - q.len() as i32).min(200));
    }
    if let Some(pos) = c.find(&q) {
        let word_bonus = if pos == 0 || matches!(c.as_bytes()[pos - 1], b' ' | b'-' | b'_' | b'.') {
            120
        } else {
            0
        };
        return Some(500 + word_bonus - pos as i32 * 4);
    }
    let mut qi = q.chars().peekable();
    let mut score = 200i32;
    let mut prev_match = false;
    for (idx, ch) in c.chars().enumerate() {
        if qi.peek() == Some(&ch) {
            qi.next();
            if prev_match {
                score += 18;
            }
            if idx == 0 {
                score += 25;
            }
            prev_match = true;
        } else {
            prev_match = false;
        }
    }
    if qi.peek().is_none() {
        Some(score - (c.len() as i32).min(100))
    } else {
        None
    }
}
