//! An organisation's people: who is in, inviting someone, removing someone.

use dioxus::prelude::*;
use tramed_api::organisation::{Member, Membership, Role};

use crate::app::{Route, use_changes};
use crate::components::{Brand, Callout, FrontMessage, FrontPage};
use crate::data::server::{self, Trouble};
use crate::view::home::people;

/// What the page needs before it can show anything.
#[derive(Clone, PartialEq)]
struct Opened {
    my_email: String,
    membership: Membership,
    members: Vec<Member>,
}

/// `Ok(None)`: nobody is signed in. A person who is not in the organisation
/// gets the server's own refusal, which does not say whether it exists.
async fn open(organisation: String) -> Result<Option<Opened>, Trouble> {
    let Some(me) = server::me().await? else {
        return Ok(None);
    };
    // The address names the organisation; the rest of the API wants its
    // number.
    let membership = server::place(&organisation, None).await?.membership;
    let members = server::members(membership.organisation.id).await?;
    Ok(Some(Opened {
        my_email: me.email,
        membership,
        members,
    }))
}

/// The people page of one organisation.
#[component]
pub fn Organisation(organisation: String) -> Element {
    let opened = use_resource(move || open(organisation.clone()));
    let state = opened.read().clone();
    match state {
        None => rsx! {
            FrontPage {
                p { class: "front-wait", role: "status", "Opening the organisation…" }
            }
        },
        Some(Ok(Some(found))) => rsx! {
            main { class: "main home",
                header { class: "home-top",
                    Brand {}
                    Link { to: Route::Login {}, "Back to your projects" }
                }
                People { organisation: found.membership.organisation.id, opened: found }
            }
        },
        Some(Ok(None)) => rsx! {
            FrontMessage {
                title: "Sign in to see this organisation",
                lead: "You are not signed in, or your session has ended.",
                Link { to: Route::Login {}, class: "button primary", "Sign in" }
            }
        },
        Some(Err(trouble)) => rsx! {
            FrontMessage {
                title: "The organisation could not be opened",
                Callout { text: "{trouble}" }
                Link { to: Route::Login {}, class: "button", "Back to your projects" }
            }
        },
    }
}

#[component]
fn People(organisation: u64, opened: Opened) -> Element {
    let my_role = opened.membership.role;
    let my_email = opened.my_email.clone();
    let mut members = use_signal(|| opened.members.clone());
    // Someone invited or removed by another owner shows without a reload.
    use_changes(Some(server::MY_CHANGES.to_owned()), move || async move {
        if let Ok(now) = server::members(organisation).await {
            members.set(now);
        }
    });
    let mut email = use_signal(String::new);
    let mut trouble = use_signal(|| None::<Trouble>);
    let mut said = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);

    let invite = move |event: FormEvent| {
        event.prevent_default();
        // As the server keeps it, so that what is said back is what is listed.
        let address = email().trim().to_lowercase();
        if address.is_empty() || busy() {
            return;
        }
        busy.set(true);
        spawn(async move {
            match server::invite(organisation, &address).await {
                Ok(now) => {
                    members.set(now);
                    email.set(String::new());
                    trouble.set(None);
                    said.set(Some(format!(
                        "{address} is in. Tramed did not write to them: tell them to sign in \
                         with that address."
                    )));
                }
                Err(found) => {
                    said.set(None);
                    trouble.set(Some(found));
                }
            }
            busy.set(false);
        });
    };

    let rows = people(&members(), &my_email, my_role);
    rsx! {
        h1 { class: "page-title", "{opened.membership.organisation.name}" }
        p { class: "page-lead",
            "Everyone here sees and changes every project of this organisation. "
            if my_role == Role::Owner {
                "As an owner, you invite and remove people."
            } else {
                "Only an owner invites and removes people."
            }
        }

        section { class: "section", aria_label: "People",
            div { class: "section-head",
                h2 { class: "section-title", "People" }
            }
            div { class: "card rows",
                for row in rows {
                    div { key: "{row.email}", class: "home-person",
                        span { class: "home-person-who",
                            span { class: "item-title",
                                "{row.email}"
                                if row.you {
                                    " (you)"
                                }
                            }
                            span { class: "item-meta tone-muted", "{row.line} · {row.role}" }
                        }
                        if row.can_remove {
                            button {
                                r#type: "button",
                                class: "link-button",
                                disabled: busy(),
                                onclick: move |_| {
                                    let address = row.email.clone();
                                    busy.set(true);
                                    spawn(async move {
                                        match server::remove(organisation, &address).await {
                                            Ok(now) => {
                                                members.set(now);
                                                trouble.set(None);
                                                said.set(Some(format!(
                                                    "{address} no longer reaches this organisation's projects."
                                                )));
                                            }
                                            Err(found) => {
                                                said.set(None);
                                                trouble.set(Some(found));
                                            }
                                        }
                                        busy.set(false);
                                    });
                                },
                                "Remove"
                            }
                        }
                    }
                }
            }
        }

        if my_role == Role::Owner {
            section { class: "section", aria_label: "Invite someone",
                div { class: "section-head",
                    h2 { class: "section-title", "Invite someone" }
                    span { class: "section-note",
                        "They do not need an account: they sign in with this address and are in."
                    }
                }
                form { class: "home-inline", onsubmit: invite,
                    label { class: "label", r#for: "invite", "Email address" }
                    input {
                        id: "invite",
                        class: "field",
                        r#type: "email",
                        required: true,
                        value: "{email}",
                        oninput: move |event| email.set(event.value()),
                    }
                    button { r#type: "submit", class: "button", disabled: busy(),
                        if busy() { "Inviting…" } else { "Invite" }
                    }
                }
            }
        }
        if let Some(text) = said() {
            p { class: "page-lead", role: "status", "{text}" }
        }
        if let Some(found) = trouble() {
            p { class: "home-trouble", role: "alert", "{found}" }
        }
    }
}
