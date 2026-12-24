use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

const MIB: u64 = 1 << 20;

fn available_at_launch(
    bytes: u64,
    explicit_memory: Option<u64>,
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
        unified_device_cap: None,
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
