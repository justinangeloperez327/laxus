use laxus::prelude::*;

/// Sent after registration.
pub struct WelcomeMail {
    pub name: String,
}

impl Mailable for WelcomeMail {
    fn subject(&self) -> String {
        format!("Welcome, {}!", self.name)
    }

    fn view(&self) -> Option<(&str, laxus::minijinja::Value)> {
        Some(("mail.welcome_mail", context! { name => self.name.clone() }))
    }
}

/// Sent to an author when their post is published.
pub struct PostLiveMail {
    pub name: String,
    pub title: String,
}

impl Mailable for PostLiveMail {
    fn subject(&self) -> String {
        format!("\"{}\" is live", self.title)
    }

    fn text(&self) -> Option<String> {
        Some(format!(
            "Hi {}, your post \"{}\" is now published.",
            self.name, self.title
        ))
    }
}
