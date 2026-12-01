//! The Listener's account over a session: signing in, and keeping a
//! session Deezer accepts once it refuses the one held.

use std::time::{Duration, Instant};

use crate::deezer::{Session, SignInError};
use crate::ui::sign_in_screen::SignInScreen;

/// The least time between two checks of the ARL after Deezer refused the
/// session, so that a session refused again right after its renewal is not
/// renewed in a loop. Also the wait before retrying a check that failed.
const RENEWAL_INTERVAL: Duration = Duration::from_secs(10);

pub(super) const ARL_EXPIRED: &str = "Deezer no longer accepts your ARL: it expired or was revoked. Paste a fresh one to carry on where you were.";
const NO_LONGER_PAID: &str =
    "Your Deezer account is no longer on a paid offer: a paid Deezer subscription is required.";

pub(super) struct Account {
    state: State,
    /// When the ARL was last checked again after Deezer refused the session.
    last_renewal: Option<Instant>,
}

enum State {
    SignedOut(SignInScreen),
    SignedIn(Session),
    /// Deezer refused the session; the ARL is checked again to tell a stale
    /// session from an ARL that expired or was revoked. Nothing else is sent
    /// meanwhile.
    Renewing {
        session: Session,
        /// When the check is due to be sent; `None` once it has been.
        send_at: Option<Instant>,
    },
    /// Deezer no longer accepts the ARL. The Track playing finishes from
    /// memory, then the sign-in screen comes back with `problem`.
    Expired {
        problem: String,
    },
}

impl Account {
    pub(super) fn signed_out(sign_in: SignInScreen) -> Self {
        Self {
            state: State::SignedOut(sign_in),
            last_renewal: None,
        }
    }

    /// The session to send requests with, unless there is none Deezer is
    /// known to accept.
    pub(super) fn session(&self) -> Option<&Session> {
        match &self.state {
            State::SignedIn(session) => Some(session),
            _ => None,
        }
    }

    /// The sign-in screen, while signed out.
    pub(super) fn sign_in_screen(&self) -> Option<&SignInScreen> {
        match &self.state {
            State::SignedOut(sign_in) => Some(sign_in),
            _ => None,
        }
    }

    pub(super) fn sign_in_screen_mut(&mut self) -> Option<&mut SignInScreen> {
        match &mut self.state {
            State::SignedOut(sign_in) => Some(sign_in),
            _ => None,
        }
    }

    pub(super) fn signed_in(&mut self, session: Session) {
        self.state = State::SignedIn(session);
    }

    /// Deezer refused the session: the ARL is to be checked again before
    /// anything else is sent.
    pub(super) fn session_expired(&mut self, now: Instant) {
        let State::SignedIn(session) = &self.state else {
            return;
        };
        let send_at = self
            .last_renewal
            .map_or(now, |last| now.max(last + RENEWAL_INTERVAL));
        self.state = State::Renewing {
            session: session.clone(),
            send_at: Some(send_at),
        };
    }

    /// The session whose ARL is to be checked again now, if one is.
    pub(super) fn due_renewal(&self, now: Instant) -> Option<&Session> {
        match &self.state {
            State::Renewing { session, send_at } if send_at.is_some_and(|due| due <= now) => {
                Some(session)
            }
            _ => None,
        }
    }

    pub(super) fn renewal_sent(&mut self, now: Instant) {
        if let State::Renewing { send_at, .. } = &mut self.state {
            *send_at = None;
            self.last_renewal = Some(now);
        }
    }

    pub(super) fn renewal_postponed(&mut self, until: Instant) {
        if let State::Renewing { send_at, .. } = &mut self.state {
            *send_at = Some(until);
        }
    }

    pub(super) fn is_renewing(&self) -> bool {
        matches!(self.state, State::Renewing { .. })
    }

    /// Takes in what checking the ARL again found, if it was being checked.
    pub(super) fn renewal_finished(&mut self, verdict: Result<Session, SignInError>, now: Instant) {
        let State::Renewing { send_at, .. } = &mut self.state else {
            return;
        };
        self.state = match verdict {
            Ok(session) => State::SignedIn(session),
            Err(SignInError::Rejected) => State::Expired {
                problem: ARL_EXPIRED.to_owned(),
            },
            Err(SignInError::FreeAccount) => State::Expired {
                problem: NO_LONGER_PAID.to_owned(),
            },
            // Not being able to check the ARL says nothing about it: it is
            // checked again later, and the Listener is not signed out.
            Err(SignInError::Failed(_)) => {
                *send_at = Some(now + RENEWAL_INTERVAL);
                return;
            }
        };
    }

    /// Whether Deezer no longer accepts the ARL.
    pub(super) fn is_expired(&self) -> bool {
        matches!(self.state, State::Expired { .. })
    }

    /// Brings the sign-in screen back once the ARL has expired, saying why.
    pub(super) fn sign_out_expired(&mut self) {
        if let State::Expired { problem } = &self.state {
            self.state = State::SignedOut(SignInScreen::with_problem(problem.clone()));
        }
    }
}
