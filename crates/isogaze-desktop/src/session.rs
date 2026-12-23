#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionId(u64);

#[derive(Debug)]
pub struct FromSession<T> {
    session: SessionId,
    content: T,
}

impl<T> FromSession<T> {
    pub fn new(session: SessionId, content: T) -> Self {
        Self { session, content }
    }
}

#[derive(Debug)]
pub enum Arrival<T> {
    Current(T),
    Opening(T),
    Late(T),
}

#[derive(Debug, Default)]
pub struct Sessions {
    last: SessionId,
    current: SessionId,
    opening: Option<SessionId>,
}

impl Sessions {
    pub fn current(&self) -> SessionId {
        self.current
    }

    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    pub fn reserve(&mut self) -> SessionId {
        self.last.0 += 1;
        self.last
    }

    pub fn expect(&mut self, session: SessionId) {
        self.opening = Some(session);
    }

    pub fn show_opening(&mut self) {
        if let Some(session) = self.opening.take() {
            self.current = session;
        }
    }

    pub fn give_up_opening(&mut self) {
        self.opening = None;
    }

    pub fn receive<T>(&self, from: FromSession<T>) -> Arrival<T> {
        if from.session == self.current {
            Arrival::Current(from.content)
        } else if Some(from.session) == self.opening {
            Arrival::Opening(from.content)
        } else {
            Arrival::Late(from.content)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_is_current_only_in_the_session_that_asked_for_it() {
        let mut sessions = Sessions::default();
        let first = sessions.current();
        let abandoned = sessions.reserve();
        sessions.expect(abandoned);
        let second = sessions.reserve();
        sessions.expect(second);
        let receive = |sessions: &Sessions, id| sessions.receive(FromSession::new(id, ()));
        assert!(matches!(receive(&sessions, first), Arrival::Current(())));
        assert!(matches!(receive(&sessions, second), Arrival::Opening(())));
        assert!(matches!(receive(&sessions, abandoned), Arrival::Late(())));
        sessions.show_opening();
        assert!(matches!(receive(&sessions, second), Arrival::Current(())));
        assert!(matches!(receive(&sessions, first), Arrival::Late(())));
    }
}
