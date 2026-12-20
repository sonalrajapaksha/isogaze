use isogaze_core::vtk_series::{SeriesError, SourceGeneration};
use std::path::PathBuf;

#[test]
fn invalidation_rejects_stale_reads_and_new_reads_carry_the_new_generation() {
    let source = SourceGeneration::default();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/phase-02/time-series/f-time.pvd");
    let original = source.current();
    assert_eq!(
        source
            .read_frame(&path, 0, original, None)
            .unwrap()
            .frame
            .dataset
            .source_generation,
        original
    );
    let next = source.invalidate().unwrap();
    assert!(matches!(
        source.read_frame(&path, 0, original, None),
        Err(SeriesError::StaleSourceGeneration { .. })
    ));
    assert_eq!(
        source
            .read_frame(&path, 0, next, None)
            .unwrap()
            .frame
            .dataset
            .source_generation,
        next
    );
}
