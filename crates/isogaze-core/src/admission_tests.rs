use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

const MIB: u64 = 1 << 20;

fn available_at_launch(
    bytes: u64,
    explicit_memory: Option<u64>,
) -> (ProductBudgets, Arc<AtomicU64>) {
    available_with_device_cap(bytes, explicit_memory, None)
}

fn available_with_device_cap(
    bytes: u64,
    explicit_memory: Option<u64>,
    unified_device_cap: Option<u64>,
) -> (ProductBudgets, Arc<AtomicU64>) {
    let available = Arc::new(AtomicU64::new(bytes));
    let live = Arc::clone(&available);
    let probe = Arc::new(move || {
        Some(HostMemorySnapshot {
            total_bytes: 8192 * MIB,
            available_bytes: live.load(Ordering::Relaxed),
            unified_memory: true,
        })
    });
    let limits = MemoryPolicy::default().compute_budgets(&probe().unwrap(), None);
    let mut budgets = ProductBudgets::with_limits(Resources {
        memory: explicit_memory.unwrap_or(limits.host_budget_bytes),
        shared: limits.gpu_budget_bytes,
        disk: 1 << 30,
    });
    let refresh = MemoryRefresh {
        probe,
        memory: explicit_memory.is_none(),
        shared: true,
        is_one_pool: true,
        unified_device_cap,
    };
    budgets.budget = budgets
        .budget
        .with_headroom(move |amount| refresh.sample(amount));
    (budgets, available)
}

fn memory(bytes: u64) -> Resources {
    Resources {
        memory: bytes,
        ..Resources::default()
    }
}

#[test]
fn low_at_launch_accepts_the_same_request_after_memory_is_freed() {
    let (budgets, available) = available_at_launch(512 * MIB, None);
    let request = Resources {
        memory: 512 * MIB,
        shared: 512 * MIB,
        disk: 0,
    };
    assert!(budgets.reserve(request, "model").is_err());
    available.store(2048 * MIB, Ordering::Relaxed);
    assert_eq!(budgets.reserve(request, "model").unwrap().amount(), request);
}

#[test]
fn falling_free_memory_prevents_a_stale_admission() {
    let (budgets, available) = available_at_launch(2048 * MIB, None);
    let held = budgets.reserve(memory(256 * MIB), "first model").unwrap();
    held.mark_allocated();
    available.store(512 * MIB, Ordering::Relaxed);
    let error = budgets
        .reserve(memory(512 * MIB), "next model")
        .unwrap_err();
    assert!(
        matches!(error, AdmissionError::Refused { host_free: Some(free), .. } if free == 512 * MIB)
    );
    assert!(error.to_string().contains("Close other apps and try again"));
    let headroom = MemoryPolicy::default()
        .compute_budgets(
            &HostMemorySnapshot {
                available_bytes: 512 * MIB,
                total_bytes: 8192 * MIB,
                unified_memory: true,
            },
            None,
        )
        .host_budget_bytes;
    assert_eq!(budgets.limits().memory, held.amount().memory + headroom);
    budgets
        .reserve(memory(headroom), "smaller allocation")
        .unwrap();
}

#[test]
fn impossible_requests_and_explicit_limits_remain_refused() {
    let (budgets, available) = available_at_launch(512 * MIB, None);
    let impossible = memory(8192 * MIB);
    assert!(budgets.reserve(impossible, "oversize").is_err());
    available.store(4096 * MIB, Ordering::Relaxed);
    assert!(budgets.reserve(impossible, "oversize").is_err());
    let (fixed, available) = available_at_launch(512 * MIB, Some(256 * MIB));
    available.store(4096 * MIB, Ordering::Relaxed);
    assert!(fixed.reserve(memory(512 * MIB), "fixed").is_err());
    assert_eq!(fixed.limits().memory, 256 * MIB);
}

#[test]
fn direct_picture_reservations_remeasure_the_shared_pool() {
    let (budgets, available) = available_at_launch(512 * MIB, None);
    let picture = Resources {
        shared: 256 * MIB,
        ..Resources::default()
    };
    assert!(budgets.budget().try_reserve(picture).is_err());
    available.store(2048 * MIB, Ordering::Relaxed);
    assert_eq!(
        budgets.budget().try_reserve(picture).unwrap().amount(),
        picture
    );
}

fn shared(bytes: u64) -> Resources {
    Resources {
        shared: bytes,
        ..Resources::default()
    }
}

fn headroom_of(available_bytes: u64) -> u64 {
    MemoryPolicy::default()
        .compute_budgets(
            &HostMemorySnapshot {
                available_bytes,
                total_bytes: 8192 * MIB,
                unified_memory: true,
            },
            None,
        )
        .host_budget_bytes
}

#[test]
fn reserved_bytes_that_are_not_allocated_yet_are_not_free() {
    let (budgets, _) = available_at_launch(4096 * MIB, None);
    let headroom = headroom_of(4096 * MIB);
    let _opening = budgets
        .reserve(memory(headroom / 10 * 8), "first model")
        .unwrap();
    assert!(
        budgets
            .reserve(memory(headroom / 10 * 3), "second model")
            .is_err()
    );
    budgets
        .reserve(memory(headroom / 10), "small model")
        .unwrap();
}

#[test]
fn a_reading_model_and_a_picture_share_one_pool() {
    let (budgets, _) = available_with_device_cap(4096 * MIB, None, Some(u64::MAX));
    let headroom = headroom_of(4096 * MIB);
    let _opening = budgets.reserve(memory(headroom / 10 * 8), "model").unwrap();
    assert!(
        budgets
            .reserve(shared(headroom / 10 * 3), "picture")
            .is_err()
    );
}

#[test]
fn the_device_cap_limits_the_total_of_all_pictures() {
    let (budgets, _) = available_with_device_cap(4096 * MIB, None, Some(300 * MIB));
    let _first = budgets.reserve(shared(200 * MIB), "first").unwrap();
    assert!(budgets.reserve(shared(150 * MIB), "second").is_err());
    let _second = budgets.reserve(shared(100 * MIB), "second").unwrap();
    assert_eq!(budgets.limits().shared, 300 * MIB);
}

#[test]
fn a_model_that_was_read_is_counted_once() {
    let (budgets, available) = available_at_launch(4096 * MIB, None);
    let reserved = budgets
        .reserve(memory(headroom_of(4096 * MIB) / 2), "model")
        .unwrap();
    let mut admission = SourceAdmission::holding(reserved);
    admission.finish_reading_bytes(512 * MIB);
    available.store(3584 * MIB, Ordering::Relaxed);
    let headroom = headroom_of(3584 * MIB);
    budgets.reserve(memory(headroom), "next model").unwrap();
    assert!(budgets.reserve(memory(headroom + 1), "too large").is_err());
}

#[test]
fn the_picture_share_of_a_model_is_free_only_while_a_picture_uses_it() {
    let (budgets, _) = available_with_device_cap(4096 * MIB, None, Some(u64::MAX));
    let headroom = headroom_of(4096 * MIB);
    let share = 192 * MIB;
    let admission = SourceAdmission::holding(budgets.reserve(shared(share), "model").unwrap());
    let fits = |bytes| budgets.reserve(shared(bytes), "picture").is_ok();
    assert!(fits(headroom - share) && !fits(headroom - share + 1));
    admission.use_for_picture(share);
    admission.use_for_picture(share);
    admission.picture_was_released(share);
    assert!(fits(headroom));
    admission.picture_was_released(share);
    assert!(fits(headroom - share) && !fits(headroom - share + 1));
}

#[test]
fn the_part_of_the_share_that_the_first_picture_leaves_over_is_given_back() {
    let (budgets, _) = available_with_device_cap(4096 * MIB, None, Some(u64::MAX));
    let headroom = headroom_of(4096 * MIB);
    let share = Resources {
        memory: 100 * MIB,
        shared: 192 * MIB,
        disk: 0,
    };
    let mut admission = SourceAdmission::holding(budgets.reserve(share, "model").unwrap());
    admission.finish_reading_bytes(100 * MIB);
    assert_eq!(budgets.budget().promised(), shared(192 * MIB));
    admission.use_for_picture(17 * MIB);
    assert_eq!(budgets.budget().promised(), Resources::default());
    assert_eq!(admission.picture_share(), 17 * MIB);
    assert_eq!(budgets.held(), admission.holds());
    assert!(budgets.reserve(memory(headroom), "clip").is_ok());
}
