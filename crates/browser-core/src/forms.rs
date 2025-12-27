use url::Url;

use crate::{error::CoreError, navigation::percent_encode_query};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormMethod {
    Get,
    Post,
}

impl FormMethod {
    pub fn from_attr(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("post") => FormMethod::Post,
            _ => FormMethod::Get,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            FormMethod::Get => "GET",
            FormMethod::Post => "POST",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectOption {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormControlKind {
    Text {
        value: String,
        placeholder: String,
    },
    Password {
        value: String,
        placeholder: String,
    },
    Checkbox {
        checked: bool,
        value: String,
    },
    Radio {
        checked: bool,
        value: String,
    },
    Select {
        options: Vec<SelectOption>,
        selected: usize,
    },
    Submit {
        label: String,
        value: String,
    },
    Hidden {
        value: String,
    },
}

impl FormControlKind {
    pub fn is_visible(&self) -> bool {
        !matches!(self, FormControlKind::Hidden { .. })
    }

    pub fn is_text_editable(&self) -> bool {
        matches!(
            self,
            FormControlKind::Text { .. } | FormControlKind::Password { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    pub id: usize,
    pub action: Url,
    pub method: FormMethod,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormField {
    pub id: usize,
    pub form_id: usize,
    pub name: String,
    pub label: String,
    pub kind: FormControlKind,
}

impl FormField {
    pub fn display_label(&self) -> &str {
        if !self.label.is_empty() {
            &self.label
        } else if !self.name.is_empty() {
            &self.name
        } else {
            "Field"
        }
    }

    pub fn text_value(&self) -> Option<&str> {
        match &self.kind {
            FormControlKind::Text { value, .. } | FormControlKind::Password { value, .. } => {
                Some(value.as_str())
            }
            _ => None,
        }
    }

    pub fn text_value_mut(&mut self) -> Option<&mut String> {
        match &mut self.kind {
            FormControlKind::Text { value, .. } | FormControlKind::Password { value, .. } => {
                Some(value)
            }
            _ => None,
        }
    }

    pub fn cycle_select(&mut self, forward: bool) -> bool {
        if let FormControlKind::Select { options, selected } = &mut self.kind {
            if options.is_empty() {
                return false;
            }
            let len = options.len();
            *selected = if forward {
                (*selected + 1) % len
            } else {
                (*selected + len - 1) % len
            };
            true
        } else {
            false
        }
    }
}

/// Serialized HTTP request produced by submitting an HTML [`Form`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormSubmission {
    pub url: Url,
    pub method: FormMethod,
    pub body: Option<String>,
}

/// Checks a radio button while unchecking every sibling radio button in the same
/// `(form_id, name)` group.
pub fn select_radio(fields: &mut [FormField], target_id: usize) -> bool {
    let Some((form_id, name)) = fields.get(target_id).and_then(|f| match f.kind {
        FormControlKind::Radio { .. } => Some((f.form_id, f.name.clone())),
        _ => None,
    }) else {
        return false;
    };

    for field in fields.iter_mut() {
        if field.form_id == form_id && field.name == name {
            if let FormControlKind::Radio { checked, .. } = &mut field.kind {
                *checked = field.id == target_id;
            }
        }
    }
    true
}

/// Toggles a checkbox field in place.
pub fn toggle_checkbox(fields: &mut [FormField], target_id: usize) -> bool {
    if let Some(field) = fields.get_mut(target_id)
        && let FormControlKind::Checkbox { checked, .. } = &mut field.kind
    {
        *checked = !*checked;
        return true;
    }
    false
}

/// Serializes all successful controls belonging to `form` into either a `GET` URL
/// with query parameters or a `POST` `application/x-www-form-urlencoded` payload.
pub fn build_submission(
    form: &Form,
    fields: &[FormField],
    submitter_id: Option<usize>,
) -> Result<FormSubmission, CoreError> {
    let mut pairs: Vec<(String, String)> = Vec::new();

    for field in fields.iter().filter(|f| f.form_id == form.id) {
        if field.name.is_empty() {
            continue;
        }
        match &field.kind {
            FormControlKind::Text { value, .. }
            | FormControlKind::Password { value, .. }
            | FormControlKind::Hidden { value } => {
                pairs.push((field.name.clone(), value.clone()));
            }
            FormControlKind::Checkbox { checked, value }
            | FormControlKind::Radio { checked, value } => {
                if *checked {
                    pairs.push((field.name.clone(), value.clone()));
                }
            }
            FormControlKind::Select { options, selected } => {
                if let Some(opt) = options.get(*selected) {
                    pairs.push((field.name.clone(), opt.value.clone()));
                }
            }
            FormControlKind::Submit { value, .. } => {
                if submitter_id == Some(field.id) {
                    pairs.push((field.name.clone(), value.clone()));
                }
            }
        }
    }

    let encoded = encode_form_pairs(&pairs);

    match form.method {
        FormMethod::Get => {
            let mut url = form.action.clone();
            url.set_fragment(None);
            if encoded.is_empty() {
                url.set_query(None);
            } else {
                url.set_query(Some(&encoded));
            }
            Ok(FormSubmission {
                url,
                method: FormMethod::Get,
                body: None,
            })
        }
        FormMethod::Post => Ok(FormSubmission {
            url: form.action.clone(),
            method: FormMethod::Post,
            body: Some(encoded),
        }),
    }
}

pub fn encode_form_pairs(pairs: &[(String, String)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode_query(k), percent_encode_query(v)))
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_get_and_post_submissions_respecting_checkbox_radio_select_and_hidden() {
        let get_form = Form {
            id: 0,
            action: Url::parse("https://lite.duckduckgo.com/lite/").unwrap(),
            method: FormMethod::Get,
        };
        let post_form = Form {
            id: 1,
            action: Url::parse("https://news.ycombinator.com/login").unwrap(),
            method: FormMethod::Post,
        };

        let mut fields = vec![
            FormField {
                id: 0,
                form_id: 0,
                name: "q".into(),
                label: "Search".into(),
                kind: FormControlKind::Text {
                    value: "rust ratatui".into(),
                    placeholder: String::new(),
                },
            },
            FormField {
                id: 1,
                form_id: 1,
                name: "csrf".into(),
                label: String::new(),
                kind: FormControlKind::Hidden {
                    value: "tok123".into(),
                },
            },
            FormField {
                id: 2,
                form_id: 1,
                name: "acct".into(),
                label: "Username".into(),
                kind: FormControlKind::Text {
                    value: "alice".into(),
                    placeholder: String::new(),
                },
            },
            FormField {
                id: 3,
                form_id: 1,
                name: "pw".into(),
                label: "Password".into(),
                kind: FormControlKind::Password {
                    value: "s3cr&t".into(),
                    placeholder: String::new(),
                },
            },
            FormField {
                id: 4,
                form_id: 1,
                name: "remember".into(),
                label: "Remember".into(),
                kind: FormControlKind::Checkbox {
                    checked: false,
                    value: "yes".into(),
                },
            },
            FormField {
                id: 5,
                form_id: 1,
                name: "role".into(),
                label: "Reader".into(),
                kind: FormControlKind::Radio {
                    checked: true,
                    value: "reader".into(),
                },
            },
            FormField {
                id: 6,
                form_id: 1,
                name: "role".into(),
                label: "Author".into(),
                kind: FormControlKind::Radio {
                    checked: false,
                    value: "author".into(),
                },
            },
            FormField {
                id: 7,
                form_id: 1,
                name: "lang".into(),
                label: "Language".into(),
                kind: FormControlKind::Select {
                    options: vec![
                        SelectOption {
                            value: "en".into(),
                            label: "English".into(),
                        },
                        SelectOption {
                            value: "de".into(),
                            label: "Deutsch".into(),
                        },
                    ],
                    selected: 0,
                },
            },
            FormField {
                id: 8,
                form_id: 1,
                name: "action".into(),
                label: "Login".into(),
                kind: FormControlKind::Submit {
                    label: "Login".into(),
                    value: "go".into(),
                },
            },
        ];

        let get_sub = build_submission(&get_form, &fields, None).unwrap();
        assert_eq!(get_sub.method, FormMethod::Get);
        assert_eq!(
            get_sub.url.as_str(),
            "https://lite.duckduckgo.com/lite/?q=rust+ratatui"
        );
        assert!(get_sub.body.is_none());

        assert!(toggle_checkbox(&mut fields, 4));
        assert!(select_radio(&mut fields, 6));
        assert!(fields[7].cycle_select(true));

        let post_sub = build_submission(&post_form, &fields, Some(8)).unwrap();
        assert_eq!(post_sub.method, FormMethod::Post);
        assert_eq!(
            post_sub.body.as_deref(),
            Some("csrf=tok123&acct=alice&pw=s3cr%26t&remember=yes&role=author&lang=de&action=go")
        );
    }
}
