use laxus::prelude::*;

/// Scheduled tasks. Run `laxus schedule:work` (or call `laxus schedule:run` every minute from cron).
pub fn schedule(schedule: &mut Schedule) {
    schedule.command("inspire").hourly();
}
