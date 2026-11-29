use laxus::prelude::*;

/// Sent after registration and from "resend verification email".
pub struct VerifyEmailMail {
    pub name: String,
    pub url: String,
}

impl Mailable for VerifyEmailMail {
    fn subject(&self) -> String {
        "Verify your email address".into()
    }

    fn view(&self) -> Option<(&str, laxus::minijinja::Value)> {
        Some((
            "mail.verify_email",
            context! { name => self.name.clone(), url => self.url.clone() },
        ))
    }
}

/// Sent from "forgot password".
pub struct ResetPasswordMail {
    pub name: String,
    pub url: String,
}

impl Mailable for ResetPasswordMail {
    fn subject(&self) -> String {
        "Reset your password".into()
    }

    fn view(&self) -> Option<(&str, laxus::minijinja::Value)> {
        Some((
            "mail.reset_password",
            context! { name => self.name.clone(), url => self.url.clone() },
        ))
    }
}
