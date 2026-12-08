//! The quiet line an answered request leaves above the composer while its card folds away.
//! The real record stays in the conversation; this is only the card's last moment, worded from the answer sent.

use crate::turns::InteractionRequest;
use serde::{Deserialize, Serialize};

/// An answered request's fold text and its approval mark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldedRequest {
    /// The request's id, so a second answer restarts the fold.
    pub id: String,
    /// "Approved: Allow tool: read".
    pub text: String,
    /// False for a refusal or a dismissal: the mark is a cross.
    pub ok: bool,
}

/// An interaction answer. Only fields relevant to the folded line are modeled; form data stays generic JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InteractionAnswer {
    Select { value: String },
    Confirm { confirmed: bool },
    Input { value: String },
    Editor { value: String },
    Form { data: serde_json::Map<String, serde_json::Value> },
    Cancel,
}

/// What the folded line says about this answer. The request's first line is its subject, cut at 80 UTF-16 units.
pub fn fold_request(request: &InteractionRequest, answer: &InteractionAnswer) -> FoldedRequest {
    let subject = crate::strings::utf16_slice(crate::strings::trim_js(request.title.split('\n').next().unwrap_or("")), 0, 80);
    let (verb, ok) = match answer {
        InteractionAnswer::Cancel => ("Dismissed".into(), false),
        InteractionAnswer::Confirm { confirmed } => ((if *confirmed { "Approved" } else { "Denied" }).into(), *confirmed),
        InteractionAnswer::Select { value } if value.eq_ignore_ascii_case("deny") => ("Denied".into(), false),
        InteractionAnswer::Select { value } if value.eq_ignore_ascii_case("approve") => ("Approved".into(), true),
        InteractionAnswer::Select { value } => (format!("Chose “{}”", crate::strings::utf16_slice(value, 0, 40)), true),
        InteractionAnswer::Form { .. } => ("Submitted".into(), true),
        InteractionAnswer::Input { .. } | InteractionAnswer::Editor { .. } => ((if request.kind == "editor" { "Edited" } else { "Answered" }).into(), true),
    };
    FoldedRequest { id: request.id.clone(), text: if subject.is_empty() { verb } else { format!("{verb}: {subject}") }, ok }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Map};

    fn request() -> InteractionRequest { InteractionRequest { id: "r1".into(), kind: "confirm".into(), title: "Allow tool: read\nfile.txt".into(), options: None, extra: Map::new() } }

    #[test]
    fn names_an_approval_by_its_first_line() {
        assert_eq!(fold_request(&request(), &InteractionAnswer::Confirm { confirmed: true }), FoldedRequest { id: "r1".into(), text: "Approved: Allow tool: read".into(), ok: true });
    }

    #[test]
    fn denial_and_dismissal_get_a_cross() {
        assert_eq!(fold_request(&request(), &InteractionAnswer::Confirm { confirmed: false }).text, "Denied: Allow tool: read");
        assert!(!fold_request(&request(), &InteractionAnswer::Cancel).ok);
    }

    #[test]
    fn reads_a_select_approve_deny_or_other_choice() {
        let select = InteractionRequest { id: "r2".into(), kind: "select".into(), title: "Run it?".into(), options: Some(vec!["Approve".into(), "Deny".into()]), extra: Map::new() };
        assert_eq!(fold_request(&select, &InteractionAnswer::Select { value: "Deny".into() }).text, "Denied: Run it?");
        assert!(fold_request(&select, &InteractionAnswer::Select { value: "Approve".into() }).ok);
        assert_eq!(fold_request(&select, &InteractionAnswer::Select { value: "Blue".into() }).text, "Chose “Blue”: Run it?");
    }

    #[test]
    fn input_editor_form_and_empty_subjects_keep_their_shape() {
        let edit = InteractionRequest { kind: "editor".into(), title: "".into(), ..request() };
        assert_eq!(fold_request(&edit, &InteractionAnswer::Editor { value: "text".into() }).text, "Edited");
        assert_eq!(fold_request(&request(), &InteractionAnswer::Input { value: "yes".into() }).text, "Answered: Allow tool: read");
        assert_eq!(fold_request(&request(), &InteractionAnswer::Form { data: Map::new() }).text, "Submitted: Allow tool: read");
        let long: InteractionRequest = serde_json::from_value(json!({"id":"long","kind":"input","title":"x".repeat(100),"createdAt":0})).unwrap();
        assert_eq!(fold_request(&long, &InteractionAnswer::Input { value: "yes".into() }).text.len(), 90);
    }
}
