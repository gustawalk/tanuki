use serde::Serialize;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Queued,
    Editing,
    Sending,
    Sent,
    RemoteQueued,
    Unconfirmed,
    Failed,
    Cancelled,
}

#[derive(Serialize)]
pub struct Message {
    pub id: u64,
    pub text: String,
    pub delivery: Delivery,
    pub detail: Option<String>,
    pub attachments: usize,
    #[serde(skip)]
    images: Vec<String>,
}

pub fn validate(text: &str, images: &[String]) -> Result<(), String> {
    if text.len() > 16_384 || (text.trim().is_empty() && images.is_empty())
        || images.len() > 4 || images.iter().any(|image| image.len() > 5_593_000)
    {
        return Err("Send up to 16 KiB of text and four images of up to 4 MiB each.".into());
    }
    Ok(())
}

impl Message {
    pub fn new(id: u64, text: String, images: Vec<String>) -> Self {
        Self { id, text, delivery: Delivery::Queued, detail: None, attachments: images.len(), images }
    }

    pub fn edit(&mut self, action: &str, text: Option<String>) -> Result<(), String> {
        match (self.delivery, action) {
            (Delivery::Queued, "edit") => self.delivery = Delivery::Editing,
            (Delivery::Editing, "save") => {
                let text = text.ok_or("Enter a message.")?;
                validate(&text, &self.images)?;
                self.text = text;
                self.delivery = Delivery::Queued;
            }
            (Delivery::Editing, "resume") => self.delivery = Delivery::Queued,
            (Delivery::Queued | Delivery::Editing, "cancel") => self.finish(Delivery::Cancelled, None),
            _ => return Err("This message can no longer be changed in that way.".into()),
        }
        Ok(())
    }

    pub fn dispatch(&mut self) -> Option<(String, Vec<String>)> {
        if self.delivery != Delivery::Queued { return None; }
        self.delivery = Delivery::Sending;
        Some((self.text.clone(), std::mem::take(&mut self.images)))
    }

    pub fn finish(&mut self, delivery: Delivery, detail: Option<String>) {
        self.delivery = delivery;
        self.detail = detail;
        self.images.clear();
    }

    pub fn pending(&self) -> bool {
        matches!(self.delivery, Delivery::Queued | Delivery::Editing | Delivery::Sending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_and_cancelling_prevent_dispatch_and_uncertainty_cannot_retry() {
        let mut message = Message::new(1, "first".into(), vec!["attachment".into()]);
        message.edit("edit", None).unwrap();
        assert!(message.dispatch().is_none());
        message.edit("save", Some("edited".into())).unwrap();
        assert_eq!(message.dispatch(), Some(("edited".into(), vec!["attachment".into()])));
        assert!(message.edit("cancel", None).is_err());
        message.finish(Delivery::Unconfirmed, None);
        assert!(message.dispatch().is_none());
        assert!(message.edit("resume", None).is_err());

        let mut cancelled = Message::new(2, "second".into(), vec![]);
        cancelled.edit("cancel", None).unwrap();
        assert!(cancelled.dispatch().is_none());
    }
}
