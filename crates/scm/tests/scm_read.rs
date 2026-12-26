use therapon_core::ServiceBackend;
use therapon_scm::ScmBackend;

#[test]
fn lists_services_and_reads_detail_read_only() {
    let backend = ScmBackend;
    let services = backend.list_services().expect("list services");
    assert!(services.len() > 30, "expected a typical Windows service list, got {}", services.len());
    assert!(services.iter().all(|s| !s.name.is_empty() && !s.display_name.is_empty()));
    let described = services.iter().filter(|s| !s.description.trim().is_empty()).count();
    assert!(described > 10, "expected descriptions for many services, got {described}");
    let classified = services
        .iter()
        .filter(|s| !matches!(s.start_type, therapon_core::StartType::Unknown(_)))
        .count();
    assert!(classified > 30, "expected readable start types, got {classified}");

    // Prefer a common service; fall back to the first entry.
    let target = services
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case("Spooler") || s.name.eq_ignore_ascii_case("Dnscache"))
        .or_else(|| services.first())
        .expect("at least one service");
    let detail = backend.detail(&target.name).expect("service detail");
    assert!(!detail.binary_path.is_empty(), "binary path should be readable");
    let _ = backend.dependents(&target.name).expect("dependents query");
}