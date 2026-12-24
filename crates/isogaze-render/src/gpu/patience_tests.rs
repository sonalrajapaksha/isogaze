use super::*;
use std::sync::mpsc::channel;

const LONG: Duration = Duration::from_secs(3600);

fn wait_for_a_silent_card(
    cancellation: &CancellationToken,
    is_lost: &Arc<AtomicBool>,
    limit: Duration,
) -> Option<Result<(), GpuError>> {
    let (sender, result) = channel();
    let (cancellation, is_lost) = (cancellation.clone(), Arc::clone(is_lost));
    std::thread::spawn(move || {
        let patience = Patience {
            cancellation: &cancellation,
            is_lost: &is_lost,
            limit,
        };
        let _ = sender.send(patience.wait_until(|| Ok(false)));
    });
    result.recv_timeout(Duration::from_secs(5)).ok()
}

#[test]
fn cancel_ends_the_wait_for_a_card_that_never_answers() {
    let cancellation = CancellationToken::default();
    cancellation.cancel();
    let waited = wait_for_a_silent_card(&cancellation, &Arc::default(), LONG);
    assert!(matches!(waited, Some(Err(GpuError::Stopped))), "{waited:?}");
}

#[test]
fn a_lost_card_ends_the_wait() {
    let is_lost = Arc::new(AtomicBool::new(true));
    let waited = wait_for_a_silent_card(&CancellationToken::default(), &is_lost, LONG);
    assert!(
        matches!(waited, Some(Err(GpuError::Device(_)))),
        "{waited:?}"
    );
}

#[test]
fn a_card_that_never_answers_is_given_up() {
    let waited = wait_for_a_silent_card(
        &CancellationToken::default(),
        &Arc::default(),
        Duration::from_millis(20),
    );
    assert!(
        matches!(waited, Some(Err(GpuError::Device(_)))),
        "{waited:?}"
    );
}

#[test]
fn finished_work_ends_the_wait_without_an_error() {
    let mut polls = 0;
    let is_lost = AtomicBool::new(false);
    let patience = Patience {
        cancellation: &CancellationToken::default(),
        is_lost: &is_lost,
        limit: LONG,
    };
    patience
        .wait_until(|| {
            polls += 1;
            Ok(polls == 3)
        })
        .unwrap();
    assert_eq!(polls, 3);
}
