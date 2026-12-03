//! A project's settings about proofs: which branch decides, and when a
//! proof is due to be played again.

use dioxus::prelude::*;
use tramed_api::organisation::Project;

use crate::app::{Go, use_address, use_project};
use crate::data::server::{self, Trouble};
use crate::view::Target;
use crate::view::due::days_from;

/// The settings page of a project.
#[component]
pub fn Settings(organisation: String, project: String) -> Element {
    let _ = (organisation, project);
    let Some(writable) = use_project() else {
        return rsx! {
            div { class: "fallback",
                h1 { class: "page-title", "Project settings" }
                p { class: "page-lead",
                    "This is the sample project, which nobody can change. Open one of your own projects to see its settings."
                }
                Go { to: Target::Overview, "Back to the overview" }
            }
        };
    };
    let (organisation, project) = use_address();
    // The settings are the project's, not part of what its screens show:
    // they are read when this page opens.
    let found = use_resource(move || {
        let (organisation, project) = (organisation.clone(), project.clone());
        async move {
            server::place(&organisation, Some(&project))
                .await
                .and_then(|place| place.project.ok_or(Trouble::Unreadable))
        }
    });
    let state = found.read().clone();
    rsx! {
        div { class: "stack-28",
            header {
                h1 { class: "page-title", "Project settings" }
                p { class: "page-lead", "What counts as proof in this project, and for how long." }
            }
            match state {
                None => rsx! {
                    p { class: "page-lead", "Reading the settings…" }
                },
                Some(Err(trouble)) => rsx! {
                    p { class: "home-trouble", role: "alert", "{trouble}" }
                },
                Some(Ok(settings)) => rsx! {
                    MainBranch { number: writable.number, settings: settings.clone() }
                    PlayAgain { settings }
                },
            }
        }
    }
}

/// Which branch decides the state of the criteria.
#[component]
fn MainBranch(number: u64, settings: Project) -> Element {
    let mut current = use_signal(|| settings.main_branch.clone());
    let mut branch = use_signal(|| settings.main_branch.clone());
    let mut trouble = use_signal(|| None::<Trouble>);
    let mut busy = use_signal(|| false);
    let mut saved = use_signal(|| false);

    let save = move |event: FormEvent| {
        event.prevent_default();
        let wanted = branch().trim().to_owned();
        if wanted.is_empty() || busy() {
            return;
        }
        busy.set(true);
        saved.set(false);
        spawn(async move {
            match server::set_main_branch(number, &wanted).await {
                Ok(project) => {
                    current.set(project.main_branch.clone());
                    branch.set(project.main_branch);
                    trouble.set(None);
                    saved.set(true);
                }
                Err(found) => trouble.set(Some(found)),
            }
            busy.set(false);
        });
    };

    rsx! {
        section { class: "section", aria_label: "The branch that decides",
            div { class: "section-head",
                h2 { class: "section-title", "The branch that decides" }
                span { class: "section-note",
                    "When your CI reports its tests, only a run on this branch records proofs. A run on another branch changes nothing here."
                }
            }
            form { class: "home-inline", onsubmit: save,
                label { class: "label", r#for: "main-branch", "Branch" }
                input {
                    id: "main-branch",
                    class: "field",
                    r#type: "text",
                    required: true,
                    value: "{branch}",
                    oninput: move |event| {
                        saved.set(false);
                        branch.set(event.value());
                    },
                }
                button { r#type: "submit", class: "button", disabled: busy(),
                    if busy() { "Saving…" } else { "Save" }
                }
            }
            if saved() {
                p { class: "tone-muted home-hint", role: "status",
                    "Saved. Runs on {current} now decide."
                }
            }
            if let Some(found) = trouble() {
                p { class: "home-trouble", role: "alert", "{found}" }
            }
        }
    }
}

/// When a proof behind a "Done" is due to be played again.
#[component]
fn PlayAgain(settings: Project) -> Element {
    let writable = use_project();
    let shown = |days: Option<u32>| days.map(|days| days.to_string()).unwrap_or_default();
    let mut current = use_signal(|| settings.play_again_after_days);
    let mut typed = use_signal(|| shown(settings.play_again_after_days));
    let mut trouble = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut saved = use_signal(|| false);

    let save = move |event: FormEvent| {
        event.prevent_default();
        let Some(project) = writable else {
            return;
        };
        if busy() {
            return;
        }
        let days = match days_from(&typed()) {
            Ok(days) => days,
            Err(why) => {
                trouble.set(Some(why.to_owned()));
                return;
            }
        };
        busy.set(true);
        saved.set(false);
        spawn(async move {
            match server::set_play_again_after(project.number, days).await {
                Ok(changed) => {
                    current.set(changed.play_again_after_days);
                    trouble.set(None);
                    saved.set(true);
                    // The other screens list what is due from this number.
                    project.refresh().await;
                }
                Err(found) => trouble.set(Some(found.to_string())),
            }
            busy.set(false);
        });
    };

    rsx! {
        section { class: "section", aria_label: "Proofs to play again",
            div { class: "section-head",
                h2 { class: "section-title", "Proofs to play again" }
                span { class: "section-note",
                    "A proof is a fact about one commit, and it gets old. After this many days a \"Done\" is listed as due to be played again. Leave it empty for no reminder."
                }
            }
            form { class: "home-inline", onsubmit: save,
                label { class: "label", r#for: "play-again-after", "Days" }
                input {
                    id: "play-again-after",
                    class: "field",
                    r#type: "text",
                    inputmode: "numeric",
                    placeholder: "No reminder",
                    value: "{typed}",
                    oninput: move |event| {
                        saved.set(false);
                        typed.set(event.value());
                    },
                }
                button { r#type: "submit", class: "button", disabled: busy(),
                    if busy() { "Saving…" } else { "Save" }
                }
            }
            if saved() {
                p { class: "tone-muted home-hint", role: "status",
                    match current() {
                        Some(1) => "Saved. A proof is due after 1 day.".to_owned(),
                        Some(days) => format!("Saved. A proof is due after {days} days."),
                        None => "Saved. No proof will be listed as due.".to_owned(),
                    }
                }
            }
            if let Some(found) = trouble() {
                p { class: "home-trouble", role: "alert", "{found}" }
            }
        }
    }
}
