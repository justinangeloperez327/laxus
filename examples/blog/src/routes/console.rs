use laxus::prelude::*;

/// Scheduled tasks. Run `laxus schedule:work` (or call `laxus schedule:run` every minute from cron).
pub fn schedule(schedule: &mut Schedule) {
    schedule
        .command("digest:send --limit 10")
        .daily_at("08:00")
        .description("Daily digest");
    schedule.command("inspire").hourly();
}
