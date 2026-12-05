//! The first page: sign in, then choose a project.

use dioxus::prelude::*;
use tramed_api::account::Person;

use crate::app::{Route, SAMPLE, SAMPLE_PROJECT, SignInLink, use_changes};
use crate::data::server::{self, Trouble};
use crate::view::home::{address_hint, groups, nothing_to_open};
use tramed_api::address::{of_organisation, of_project};

/// The first page.
#[component]
pub fn Home() -> Element {
    let mut me = use_resource(server::me);
    let state = me.read().clone();
    rsx! {
        main { class: "main home",
            div { class: "brand",
                span { class: "brand-mark", aria_hidden: "true" }
                span { class: "brand-name", "tramed" }
            }
            match state {
                None => rsx! {
                    p { class: "page-lead", "Checking whether you are signed in…" }
                },
                Some(Ok(Some(person))) => rsx! {
                    Projects { person, on_signed_out: move |()| me.restart() }
                },
                Some(Ok(None)) => rsx! {
                    SignIn { on_signed_in: move |()| me.restart() }
                },
                Some(Err(trouble)) => rsx! {
                    h1 { class: "page-title", "Tramed cannot be reached" }
                    p { class: "page-lead", role: "alert", "{trouble}" }
                    button {
                        r#type: "button",
                        class: "button",
                        onclick: move |_| me.restart(),
                        "Try again"
                    }
                },
            }
            p { class: "home-aside",
                "No account yet? "
                Link {
                    to: Route::Overview {
                        organisation: SAMPLE.to_owned(),
                        project: SAMPLE_PROJECT.to_owned(),
                    },
                    "Look at the sample project"
                }
                ". It is made-up data, to show what Tramed looks like."
            }
        }
    }
}

/// The same page at `/login`: the app's first page once the landing page
/// is at `/`.
#[component]
pub fn Login() -> Element {
    rsx! {
        Home {}
    }
}

/// Where the person is in signing in.
#[derive(Clone, PartialEq)]
enum Step {
    /// Typing their address.
    Email,
    /// A code was sent to this address.
    Code(String),
    /// They came by the link in the email, which carries this code.
    Link(String),
}

/// Signing in with a code sent by email, by its link or by pasting it.
/// There is no password.
///
/// Coming by the link still asks for one click: some mail services open
/// every link of a message to check it, and would use the code up before
/// the person does.
#[component]
fn SignIn(on_signed_in: EventHandler<()>) -> Element {
    let SignInLink(mut link) = use_context();
    let mut step = use_signal(move || link.peek().clone().map_or(Step::Email, Step::Link));
    let mut email = use_signal(String::new);
    let mut code = use_signal(String::new);
    let mut trouble = use_signal(|| None::<Trouble>);
    let mut busy = use_signal(|| false);

    let ask = move |event: FormEvent| {
        event.prevent_default();
        let address = email().trim().to_owned();
        if address.is_empty() || busy() {
            return;
        }
        busy.set(true);
        spawn(async move {
            match server::start_sign_in(&address).await {
                Ok(()) => {
                    trouble.set(None);
                    step.set(Step::Code(address));
                }
                Err(found) => trouble.set(Some(found)),
            }
            busy.set(false);
        });
    };
    let mut follow = move |code: String| {
        if busy() {
            return;
        }
        busy.set(true);
        // Used or refused, the link's code is spent.
        link.set(None);
        spawn(async move {
            match server::finish_sign_in(&code).await {
                Ok(_) => on_signed_in.call(()),
                Err(found) => {
                    // A link used or too old: ask for a new one.
                    trouble.set(Some(found));
                    step.set(Step::Email);
                }
            }
            busy.set(false);
        });
    };
    let confirm = move |event: FormEvent| {
        event.prevent_default();
        let typed = code().trim().to_owned();
        if typed.is_empty() || busy() {
            return;
        }
        busy.set(true);
        spawn(async move {
            match server::finish_sign_in(&typed).await {
                Ok(_) => on_signed_in.call(()),
                Err(found) => trouble.set(Some(found)),
            }
            busy.set(false);
        });
    };

    rsx! {
        h1 { class: "page-title", "Sign in" }
        match step() {
            Step::Email => rsx! {
                p { class: "page-lead",
                    "Type your email address. Tramed sends you a link to sign in: there is no password."
                }
                form { class: "home-form", onsubmit: ask,
                    label { class: "label", r#for: "email", "Email address" }
                    input {
                        id: "email",
                        class: "field",
                        r#type: "email",
                        autocomplete: "email",
                        required: true,
                        value: "{email}",
                        oninput: move |event| email.set(event.value()),
                    }
                    button {
                        r#type: "submit",
                        class: "button primary",
                        disabled: busy(),
                        if busy() { "Sending…" } else { "Send me a link" }
                    }
                }
            },
            Step::Code(address) => rsx! {
                p { class: "page-lead",
                    "An email was sent to {address}. Click the button in it, or paste here the code it holds. It works once, for 15 minutes."
                }
                form { class: "home-form", onsubmit: confirm,
                    label { class: "label", r#for: "code", "Sign-in code" }
                    input {
                        id: "code",
                        class: "field mono",
                        r#type: "text",
                        autocomplete: "one-time-code",
                        required: true,
                        value: "{code}",
                        oninput: move |event| code.set(event.value()),
                    }
                    button {
                        r#type: "submit",
                        class: "button primary",
                        disabled: busy(),
                        if busy() { "Signing in…" } else { "Sign in" }
                    }
                    button {
                        r#type: "button",
                        class: "link-button",
                        onclick: move |_| {
                            code.set(String::new());
                            trouble.set(None);
                            step.set(Step::Email);
                        },
                        "Use another address"
                    }
                }
            },
            Step::Link(code) => rsx! {
                p { class: "page-lead",
                    "You opened the link from your sign-in email. Sign in on this browser?"
                }
                div { class: "home-form",
                    button {
                        r#type: "button",
                        class: "button primary",
                        disabled: busy(),
                        onclick: move |_| follow(code.clone()),
                        if busy() { "Signing in…" } else { "Sign in" }
                    }
                    button {
                        r#type: "button",
                        class: "link-button",
                        onclick: move |_| {
                            link.set(None);
                            trouble.set(None);
                            step.set(Step::Email);
                        },
                        "Use another address"
                    }
                }
            },
        }
        if let Some(found) = trouble() {
            p { class: "home-trouble", role: "alert", "{found}" }
        }
    }
}

/// The projects the person can open.
#[component]
fn Projects(person: Person, on_signed_out: EventHandler<()>) -> Element {
    let mut workspaces = use_resource(server::workspaces);
    // A project created elsewhere, an invitation, a removal: the list
    // follows without being reloaded.
    use_changes(Some(server::MY_CHANGES.to_owned()), move || {
        workspaces.restart();
        async {}
    });
    let mut trouble = use_signal(|| None::<Trouble>);
    let state = workspaces.read().clone();

    rsx! {
        h1 { class: "page-title", "Your projects" }
        p { class: "page-lead",
            "Signed in as {person.name} ({person.email}). "
            button {
                r#type: "button",
                class: "link-button",
                onclick: move |_| {
                    spawn(async move {
                        match server::sign_out().await {
                            // Already signed out is signed out.
                            Ok(()) | Err(Trouble::SignedOut) => on_signed_out.call(()),
                            Err(found) => trouble.set(Some(found)),
                        }
                    });
                },
                "Sign out"
            }
        }
        if let Some(found) = trouble() {
            p { class: "home-trouble", role: "alert", "{found}" }
        }
        match state {
            None => rsx! {
                p { class: "page-lead", "Loading your projects…" }
            },
            Some(Err(found)) => rsx! {
                p { class: "home-trouble", role: "alert", "{found}" }
            },
            Some(Ok(found)) => {
                let listed = groups(&found, server::now());
                rsx! {
                    if let Some(why) = nothing_to_open(&listed) {
                        p { class: "page-lead", "{why}" }
                    }
                    for group in listed {
                        section { class: "section", aria_label: "{group.organisation}",
                            div { class: "section-head",
                                h2 { class: "section-title", "{group.organisation}" }
                                span { class: "section-note",
                                    "{group.role} · "
                                    Link {
                                        to: Route::Organisation {
                                            organisation: group.address.clone(),
                                        },
                                        "People"
                                    }
                                }
                            }
                            if group.projects.is_empty() {
                                p { class: "tone-muted", "No project in this organisation yet." }
                            } else {
                                div { class: "rows",
                                    for project in group.projects {
                                        Link {
                                            key: "{project.id}",
                                            to: Route::Overview {
                                                organisation: group.address.clone(),
                                                project: project.address,
                                            },
                                            class: "card home-project",
                                            span { class: "item-title", "{project.name}" }
                                            if let Some(moved) = project.moved {
                                                span { class: "tone-muted home-moved", "{moved}" }
                                            }
                                        }
                                    }
                                }
                            }
                            NewProject { organisation: group.id, address: group.address }
                        }
                    }
                    NewOrganisation { on_created: move |()| workspaces.restart() }
                }
            }
        }
    }
}

/// Creates a project in an organisation, then opens it.
#[component]
fn NewProject(organisation: u64, address: String) -> Element {
    let shown_under = address.clone();
    let mut name = use_signal(String::new);
    let mut trouble = use_signal(|| None::<Trouble>);
    let mut busy = use_signal(|| false);
    let field = format!("new-project-{organisation}");

    let create = move |event: FormEvent| {
        event.prevent_default();
        let wanted = name().trim().to_owned();
        if wanted.is_empty() || busy() {
            return;
        }
        busy.set(true);
        let address = address.clone();
        spawn(async move {
            match server::create_project(organisation, &wanted).await {
                Ok(project) => {
                    navigator().push(Route::Overview {
                        organisation: address,
                        project: project.address,
                    });
                }
                Err(found) => trouble.set(Some(found)),
            }
            busy.set(false);
        });
    };

    rsx! {
        form { class: "home-inline", onsubmit: create,
            label { class: "label", r#for: "{field}", "New project" }
            input {
                id: "{field}",
                class: "field",
                r#type: "text",
                placeholder: "Its name",
                required: true,
                value: "{name}",
                oninput: move |event| name.set(event.value()),
            }
            button { r#type: "submit", class: "button", disabled: busy(),
                if busy() { "Creating…" } else { "Create project" }
            }
        }
        if let Some(hint) = address_hint(&name(), of_project, &format!("/{shown_under}")) {
            p { class: "tone-muted home-hint", "{hint}" }
        }
        if let Some(found) = trouble() {
            p { class: "home-trouble", role: "alert", "{found}" }
        }
    }
}

/// Creates an organisation. Whoever creates it owns it.
#[component]
fn NewOrganisation(on_created: EventHandler<()>) -> Element {
    let mut name = use_signal(String::new);
    let mut trouble = use_signal(|| None::<Trouble>);
    let mut busy = use_signal(|| false);

    let create = move |event: FormEvent| {
        event.prevent_default();
        let wanted = name().trim().to_owned();
        if wanted.is_empty() || busy() {
            return;
        }
        busy.set(true);
        spawn(async move {
            match server::create_organisation(&wanted).await {
                Ok(_) => {
                    name.set(String::new());
                    trouble.set(None);
                    on_created.call(());
                }
                Err(found) => trouble.set(Some(found)),
            }
            busy.set(false);
        });
    };

    rsx! {
        section { class: "section", aria_label: "New organisation",
            div { class: "section-head",
                h2 { class: "section-title", "New organisation" }
                span { class: "section-note",
                    "A team, a company or just you. Projects live in one, and its people see them all."
                }
            }
            form { class: "home-inline", onsubmit: create,
                label { class: "label", r#for: "new-organisation", "Name" }
                input {
                    id: "new-organisation",
                    class: "field",
                    r#type: "text",
                    required: true,
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
                button { r#type: "submit", class: "button", disabled: busy(),
                    if busy() { "Creating…" } else { "Create organisation" }
                }
            }
            if let Some(hint) = address_hint(&name(), of_organisation, "") {
                p { class: "tone-muted home-hint", "{hint}" }
            }
            if let Some(found) = trouble() {
                p { class: "home-trouble", role: "alert", "{found}" }
            }
        }
    }
}
