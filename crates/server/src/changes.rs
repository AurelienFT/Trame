//! Telling the open pages that a project changed, so that they show it
//! without being reloaded.
//!
//! Every write to a project goes through this server, whoever makes it: a
//! person in the app, an agent's session, a hook, the project's CI. When
//! one succeeds, whoever is listening to that project is told that it
//! changed, and nothing else: they then read the project again, with the
//! same rights as for any read.
//!
//! This lives in the server's memory. It reaches the pages connected to
//! this process, which is every page while Tramed runs as one process
//! (decision 0008).

use tokio::sync::broadcast;

/// What listeners are told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Something was written to this project.
    Project(u64),
    /// Something changed in this organisation: its projects or its people.
    Organisation(u64),
    /// The server is stopping: listeners are let go, so that it can.
    Stopping,
}

/// Where writes are announced and listened to.
#[derive(Debug, Clone)]
pub struct Changes {
    sender: broadcast::Sender<Change>,
}

impl Default for Changes {
    fn default() -> Self {
        // A listener that falls this far behind is told once that things
        // changed, which is all it needs to know.
        let (sender, _) = broadcast::channel(256);
        Self { sender }
    }
}

impl Changes {
    /// Says that the project changed. Nobody listening is not an error.
    pub fn changed(&self, project: u64) {
        let _ = self.sender.send(Change::Project(project));
    }

    /// Says that the organisation's projects or people changed.
    pub fn organisation_changed(&self, organisation: u64) {
        let _ = self.sender.send(Change::Organisation(organisation));
    }

    /// Lets every listener go.
    pub fn stopping(&self) {
        let _ = self.sender.send(Change::Stopping);
    }

    /// Starts listening.
    pub fn listen(&self) -> broadcast::Receiver<Change> {
        self.sender.subscribe()
    }
}

/// The project a request is about, from its path:
/// `/v1/projects/<number>/…`.
pub fn project_of(path: &str) -> Option<u64> {
    let rest = path.strip_prefix("/v1/projects/")?;
    rest.split('/').next()?.parse().ok()
}

/// The organisation a request is about, from its path:
/// `/v1/organisations/<number>/…`.
pub fn organisation_of(path: &str) -> Option<u64> {
    let rest = path.strip_prefix("/v1/organisations/")?;
    rest.split('/').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_project_of_a_request_is_read_from_its_path() {
        assert_eq!(project_of("/v1/projects/7/signals"), Some(7));
        assert_eq!(project_of("/v1/projects/7"), Some(7));
        assert_eq!(project_of("/v1/projects/7/intents/3/approval"), Some(7));
        for other in [
            "/v1/organisations/7/projects",
            "/v1/projects/",
            "/v1/projects/seven/signals",
            "/v1/sign-in",
            "/projects/7",
        ] {
            assert_eq!(project_of(other), None, "{other}");
        }
    }

    #[test]
    fn the_organisation_of_a_request_is_read_from_its_path() {
        assert_eq!(organisation_of("/v1/organisations/4/members"), Some(4));
        assert_eq!(
            organisation_of("/v1/organisations/4/projects/import"),
            Some(4)
        );
        for other in [
            "/v1/organisations",
            "/v1/organisations/",
            "/v1/projects/4/signals",
        ] {
            assert_eq!(organisation_of(other), None, "{other}");
        }
    }

    #[test]
    fn a_listener_hears_what_is_announced_after_it_started() {
        let changes = Changes::default();
        changes.changed(1);
        let mut listener = changes.listen();
        changes.changed(2);
        changes.stopping();
        assert_eq!(listener.try_recv().ok(), Some(Change::Project(2)));
        assert_eq!(listener.try_recv().ok(), Some(Change::Stopping));
        assert!(listener.try_recv().is_err());
    }
}
