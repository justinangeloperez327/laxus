use laxus::prelude::*;

/// Send with `app.mail().send(&app, &["to@example.com"], &WelcomeMail { .. }).await?`.
pub struct WelcomeMail {
    pub name: String,
}

impl Mailable for WelcomeMail {
    fn subject(&self) -> String {
        "Welcome Mail".into()
    }

    fn view(&self) -> Option<(&str, laxus::minijinja::Value)> {
        Some(("mail.welcome_mail", context! { name => self.name.clone() }))
    }
}
