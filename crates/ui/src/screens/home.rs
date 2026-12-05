//! The first page: sign in, then choose a project.

use dioxus::prelude::*;
use tramed_api::account::Person;

use crate::app::{Route, SAMPLE, SAMPLE_PROJECT, SignInLink, use_changes};
use crate::components::{AccountBar, Brand, Callout, FrontMessage, FrontPage, Panel, TextField};
use crate::data::server::{self, Trouble};
use crate::view::home::{address_hint, groups, nothing_to_open};
use tramed_api::address::{of_organisation, of_project};

/// The first page.
#[component]
pub fn Home() -> Element {
    let mut me = use_resource(server::me);
    // Said once the person signs out here, so that the sign-in form does
    // not look like something went wrong.
    let mut signed_out = use_signal(|| false);
    let state = me.read().clone();
    match state {
        None => rsx! {
            FrontPage {
                p { class: "front-wait", role: "status", "Checking whether you are signed in…" }
            }
        },
        Some(Ok(Some(person))) => rsx! {
            Projects {
                person,
                on_signed_out: move |()| {
                    signed_out.set(true);
                    me.restart();
                },
            }
        },
        Some(Ok(None)) => rsx! {
            FrontPage {
                aside: rsx! {
                    "Just looking? "
                    Link {
                        to: Route::Overview {
                            organisation: SAMPLE.to_owned(),
                            project: SAMPLE_PROJECT.to_owned(),
                        },
                        "Open the sample project"
                    }
                    ". It is made-up data, to show what Tramed looks like."
                },
                if signed_out() {
                    Callout { good: true, text: "You are signed out." }
                }
                SignIn { on_signed_in: move |()| me.restart() }
            }
        },
        Some(Err(trouble)) => rsx! {
            FrontMessage {
                title: "Tramed cannot be reached",
                Callout { text: "{trouble}" }
                button {
                    r#type: "button",
                    class: "button primary",
                    onclick: move |_| me.restart(),
                    "Try again"
                }
            }
        },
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
    /// An email was sent to this address.
    Sent(String),
    /// They came by the link in the email, which carries this code.
    Link(String),
}

/// Signing in with an email: by its link, or by pasting the code it
/// holds. There is no password.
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
    let mut said = use_signal(|| None::<&'static str>);
    let mut busy = use_signal(|| false);

    // Asks for an email to `address`: the first one, or one more.
    let mut send = move |address: String, again: bool| {
        if address.is_empty() || busy() {
            return;
        }
        busy.set(true);
        spawn(async move {
            match server::start_sign_in(&address).await {
                Ok(()) => {
                    trouble.set(None);
                    said.set(again.then_some("Another email is on its way."));
                    step.set(Step::Sent(address));
                }
                Err(found) => {
                    said.set(None);
                    trouble.set(Some(found));
                }
            }
            busy.set(false);
        });
    };
    let mut finish = move |code: String, from_link: bool| {
        if code.is_empty() || busy() {
            return;
        }
        busy.set(true);
        // Used or refused, the link's code is spent.
        link.set(None);
        spawn(async move {
            match server::finish_sign_in(&code).await {
                Ok(_) => on_signed_in.call(()),
                Err(found) => {
                    said.set(None);
                    trouble.set(Some(found));
                    if from_link {
                        // A link used or too old: ask for a new one.
                        step.set(Step::Email);
                    }
                }
            }
            busy.set(false);
        });
    };
    let mut start_over = move || {
        link.set(None);
        code.set(String::new());
        trouble.set(None);
        said.set(None);
        step.set(Step::Email);
    };

    let notes = rsx! {
        if let Some(found) = trouble() {
            Callout { text: "{found}" }
        }
        if let Some(text) = said() {
            Callout { good: true, text }
        }
    };

    match step() {
        Step::Email => rsx! {
            Panel {
                title: "Sign in to Tramed",
                lead: "Type your email address. Tramed sends you a link to sign in: there is no password.",
                form {
                    class: "panel-form",
                    onsubmit: move |event: FormEvent| {
                        event.prevent_default();
                        send(email().trim().to_owned(), false);
                    },
                    TextField {
                        id: "email",
                        label: "Email address",
                        kind: "email",
                        autocomplete: "email",
                        placeholder: "you@example.org",
                        focus: true,
                        value: email(),
                        oninput: move |typed| email.set(typed),
                    }
                    {notes}
                    button {
                        r#type: "submit",
                        class: "button primary",
                        disabled: busy(),
                        if busy() { "Sending…" } else { "Continue with email" }
                    }
                }
                p { class: "panel-foot",
                    "No account yet? It is the same form: your account is created when you first sign in."
                }
            }
        },
        Step::Sent(address) => {
            let again = address.clone();
            rsx! {
                Panel { title: "Check your email",
                    p { class: "panel-lead",
                        "A sign-in email was sent to "
                        strong { class: "panel-strong", "{address}" }
                        ". Click the button in it to sign in."
                    }
                    div { class: "divider", "or paste the code from the email" }
                    form {
                        class: "panel-form",
                        onsubmit: move |event: FormEvent| {
                            event.prevent_default();
                            finish(code().trim().to_owned(), false);
                        },
                        TextField {
                            id: "code",
                            label: "Sign-in code",
                            autocomplete: "one-time-code",
                            mono: true,
                            focus: true,
                            value: code(),
                            oninput: move |typed| code.set(typed),
                        }
                        {notes}
                        button {
                            r#type: "submit",
                            class: "button primary",
                            disabled: busy(),
                            if busy() { "Signing in…" } else { "Sign in" }
                        }
                    }
                    p { class: "panel-foot", "The link and the code work once, for 15 minutes." }
                    div { class: "panel-links",
                        button {
                            r#type: "button",
                            class: "link-button",
                            onclick: move |_| start_over(),
                            "Use another address"
                        }
                        button {
                            r#type: "button",
                            class: "link-button",
                            disabled: busy(),
                            onclick: move |_| send(again.clone(), true),
                            "Send it again"
                        }
                    }
                }
            }
        }
        Step::Link(code) => rsx! {
            Panel {
                title: "Finish signing in",
                lead: "You opened the link from your sign-in email. Sign in on this browser?",
                div { class: "panel-form",
                    {notes}
                    button {
                        r#type: "button",
                        class: "button primary",
                        disabled: busy(),
                        onclick: move |_| finish(code.clone(), true),
                        if busy() { "Signing in…" } else { "Sign in" }
                    }
                }
                div { class: "panel-links",
                    button {
                        r#type: "button",
                        class: "link-button",
                        onclick: move |_| start_over(),
                        "Use another address"
                    }
                }
            }
        },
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
        main { class: "main home",
            header { class: "home-top",
                Brand {}
                AccountBar {
                    name: person.name,
                    email: person.email,
                    on_sign_out: move |()| {
                        spawn(async move {
                            match server::sign_out().await {
                                // Already signed out is signed out.
                                Ok(()) | Err(Trouble::SignedOut) => on_signed_out.call(()),
                                Err(found) => trouble.set(Some(found)),
                            }
                        });
                    },
                }
            }
            if let Some(found) = trouble() {
                Callout { text: "{found}" }
            }
            h1 { class: "page-title", "Your projects" }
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
