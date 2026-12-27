use crate::config::Language;

/// Lightweight localization helper supporting Russian and English.
#[derive(Clone, Copy)]
pub struct I18n {
    pub lang: Language,
}

impl I18n {
    pub const fn new(lang: Language) -> Self {
        Self { lang }
    }

    pub const fn t(&self, ru: &'static str, en: &'static str) -> &'static str {
        match self.lang {
            Language::Ru => ru,
            Language::En => en,
        }
    }
}

pub fn format_duration_ms(ms: u64) -> String {
    let total_secs = ms / 1000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{}:{:02}:{:02}", hours, mins, secs)
    } else {
        format!("{}:{:02}", mins, secs)
    }
}

pub fn format_duration_secs(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "0:00".to_string();
    }
    format_duration_ms((secs * 1000.0) as u64)
}

pub fn format_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else if n >= 1_000 {
        format!("{:.2}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn format_relative_time(iso: &str, lang: Language) -> String {
    let parsed = chrono::DateTime::parse_from_rfc3339(iso)
        .ok()
        .map(|dt| dt.with_timezone(&chrono::Utc));
    let Some(dt) = parsed else {
        return iso.chars().take(10).collect();
    };
    let now = chrono::Utc::now();
    let diff = now.signed_duration_since(dt);
    let secs = diff.num_seconds().max(0);
    let mins = secs / 60;
    let hours = mins / 60;
    let days = hours / 24;
    let months = days / 30;
    let years = days / 365;

    match lang {
        Language::Ru => {
            if years > 0 {
                format!("{} г. назад", years)
            } else if months > 0 {
                format!("{} мес. назад", months)
            } else if days > 0 {
                format!("{} дн. назад", days)
            } else if hours > 0 {
                format!("{} ч. назад", hours)
            } else if mins > 0 {
                format!("{} мин. назад", mins)
            } else {
                "только что".to_string()
            }
        }
        Language::En => {
            if years > 0 {
                format!("{}y ago", years)
            } else if months > 0 {
                format!("{}mo ago", months)
            } else if days > 0 {
                format!("{}d ago", days)
            } else if hours > 0 {
                format!("{}h ago", hours)
            } else if mins > 0 {
                format!("{}m ago", mins)
            } else {
                "just now".to_string()
            }
        }
    }
}
