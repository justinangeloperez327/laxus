use laxus::prelude::*;

/// Scheduled tasks. Run `laxus schedule:work` (or call `laxus schedule:run` every minute from cron).
pub fn schedule(schedule: &mut Schedule) {
    schedule.command("cache:prune").daily_at("03:00");
    schedule.command("inspire").hourly();
}
