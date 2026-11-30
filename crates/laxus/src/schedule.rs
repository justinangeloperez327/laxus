//! Task scheduling with cron expressions, run by `schedule:run` every minute.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::{Datelike, NaiveDateTime, Timelike};

use crate::app::Application;
use crate::error::{Error, Result};

type TaskFn =
    Arc<dyn Fn(Application) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> + Send + Sync>;

#[derive(Clone)]
pub(crate) enum Action {
    Command(String),
    Call(TaskFn),
}

/// One scheduled task.
#[derive(Clone)]
pub struct Task {
    pub(crate) action: Action,
    pub description: String,
    pub expression: String,
}

impl Task {
    fn set(&mut self, expr: &str) -> &mut Self {
        self.expression = expr.to_string();
        self
    }

    /// Any 5-field cron expression (`min hour day month weekday`).
    pub fn cron(&mut self, expr: &str) -> &mut Self {
        self.set(expr)
    }
    pub fn every_minute(&mut self) -> &mut Self {
        self.set("* * * * *")
    }
    pub fn every_five_minutes(&mut self) -> &mut Self {
        self.set("*/5 * * * *")
    }
    pub fn every_ten_minutes(&mut self) -> &mut Self {
        self.set("*/10 * * * *")
    }
    pub fn every_fifteen_minutes(&mut self) -> &mut Self {
        self.set("*/15 * * * *")
    }
    pub fn every_thirty_minutes(&mut self) -> &mut Self {
        self.set("*/30 * * * *")
    }
    pub fn hourly(&mut self) -> &mut Self {
        self.set("0 * * * *")
    }
    pub fn hourly_at(&mut self, minute: u32) -> &mut Self {
        self.set(&format!("{minute} * * * *"))
    }
    pub fn daily(&mut self) -> &mut Self {
        self.set("0 0 * * *")
    }
    /// `daily_at("13:30")`.
    pub fn daily_at(&mut self, time: &str) -> &mut Self {
        let (h, m) = parse_time(time);
        self.set(&format!("{m} {h} * * *"))
    }
    pub fn weekly(&mut self) -> &mut Self {
        self.set("0 0 * * 0")
    }
    /// `weekly_on(1, "8:00")` — 0 = Sunday.
    pub fn weekly_on(&mut self, weekday: u32, time: &str) -> &mut Self {
        let (h, m) = parse_time(time);
        self.set(&format!("{m} {h} * * {weekday}"))
    }
    pub fn monthly(&mut self) -> &mut Self {
        self.set("0 0 1 * *")
    }
    /// Restricts to Monday–Friday.
    pub fn weekdays(&mut self) -> &mut Self {
        let mut parts: Vec<String> = self
            .expression
            .split_whitespace()
            .map(str::to_string)
            .collect();
        if parts.len() == 5 {
            parts[4] = "1-5".into();
        }
        let expr = parts.join(" ");
        self.set(&expr)
    }
    pub fn description(&mut self, d: &str) -> &mut Self {
        self.description = d.to_string();
        self
    }

    /// Whether the task is due at `now` (minute precision).
    pub fn is_due(&self, now: NaiveDateTime) -> bool {
        cron_matches(&self.expression, now).unwrap_or(false)
    }
}

fn parse_time(t: &str) -> (u32, u32) {
    let (h, m) = t.split_once(':').unwrap_or((t, "0"));
    (h.trim().parse().unwrap_or(0), m.trim().parse().unwrap_or(0))
}

/// The application's schedule (`routes/console.rs`).
#[derive(Clone, Default)]
pub struct Schedule {
    pub(crate) tasks: Vec<Task>,
}

impl Schedule {
    /// Runs a console command, e.g. `schedule.command("emails:send --force").daily()`.
    pub fn command(&mut self, command: &str) -> &mut Task {
        self.push(Action::Command(command.to_string()), command)
    }

    /// Runs an async closure.
    pub fn call<F, Fut>(&mut self, description: &str, f: F) -> &mut Task
    where
        F: Fn(Application) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        let f: TaskFn = Arc::new(move |app| Box::pin(f(app)));
        self.push(Action::Call(f), description)
    }

    /// Dispatches a queued job.
    pub fn job<J: crate::queue::Job + Clone>(&mut self, job: J) -> &mut Task {
        self.call(J::NAME, move |app| {
            let job = job.clone();
            async move { app.queue().dispatch(&app, job).await }
        })
    }

    fn push(&mut self, action: Action, description: &str) -> &mut Task {
        self.tasks.push(Task {
            action,
            description: description.to_string(),
            expression: "* * * * *".into(),
        });
        let last = self.tasks.len() - 1;
        &mut self.tasks[last]
    }

    pub fn tasks(&self) -> &[Task] {
        &self.tasks
    }

    /// Tasks due at `now`.
    pub fn due(&self, now: NaiveDateTime) -> Vec<Task> {
        self.tasks
            .iter()
            .filter(|t| t.is_due(now))
            .cloned()
            .collect()
    }
}

fn field_matches(field: &str, value: u32, min: u32, max: u32) -> Result<bool> {
    for part in field.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (
                r,
                s.parse::<u32>()
                    .map_err(|_| Error::msg(format!("bad cron step `{s}`")))?,
            ),
            None => (part, 1),
        };
        let (lo, hi) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (
                a.parse().map_err(|_| Error::msg("bad cron range"))?,
                b.parse().map_err(|_| Error::msg("bad cron range"))?,
            )
        } else {
            let v: u32 = range
                .parse()
                .map_err(|_| Error::msg(format!("bad cron value `{range}`")))?;
            if part.contains('/') { (v, max) } else { (v, v) }
        };
        if value >= lo && value <= hi && (value - lo) % step.max(1) == 0 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Evaluates a 5-field cron expression. Weekday 0 and 7 are Sunday.
pub fn cron_matches(expr: &str, t: NaiveDateTime) -> Result<bool> {
    let f: Vec<&str> = expr.split_whitespace().collect();
    if f.len() != 5 {
        return Err(Error::msg(format!(
            "cron expression `{expr}` must have 5 fields"
        )));
    }
    let dow = t.weekday().num_days_from_sunday();
    let dow_ok = field_matches(f[4], dow, 0, 7)? || (dow == 0 && field_matches(f[4], 7, 0, 7)?);
    Ok(field_matches(f[0], t.minute(), 0, 59)?
        && field_matches(f[1], t.hour(), 0, 23)?
        && field_matches(f[2], t.day(), 1, 31)?
        && field_matches(f[3], t.month(), 1, 12)?
        && dow_ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn cron() {
        assert!(cron_matches("* * * * *", at("2026-11-27 13:37")).unwrap());
        assert!(cron_matches("*/5 * * * *", at("2026-11-27 13:35")).unwrap());
        assert!(!cron_matches("*/5 * * * *", at("2026-11-27 13:36")).unwrap());
        assert!(cron_matches("30 8 * * 1-5", at("2026-11-27 08:30")).unwrap()); // Friday
        assert!(!cron_matches("30 8 * * 1-5", at("2026-11-29 08:30")).unwrap()); // Sunday
        assert!(cron_matches("0 0 * * 7", at("2026-11-29 00:00")).unwrap());
        assert!(cron_matches("0,15,30 * * * *", at("2026-11-29 04:15")).unwrap());
        let mut s = Schedule::default();
        s.command("inspire").daily_at("13:37").weekdays();
        assert_eq!(s.tasks()[0].expression, "37 13 * * 1-5");
        assert_eq!(s.due(at("2026-11-27 13:37")).len(), 1);
        assert!(cron_matches("bad", at("2026-11-27 13:37")).is_err());
    }
}
