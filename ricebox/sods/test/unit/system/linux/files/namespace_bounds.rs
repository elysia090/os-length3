use super::*;
#[test]
fn aggregate_limits_count_exact_names_and_content_transactionally() {
    let mut budget = NamespaceSize::default();
    assert_eq!(budget.names, 13);
    let full = (1, MAX_INPUT_NAMES, MAX_INPUT_CONTENT);
    assert_eq!(budget.include(MAX_INPUT_NAMES - 13, MAX_INPUT_CONTENT), Ok(()));
    assert_eq!((budget.entries, budget.names, budget.content), full);
    assert_eq!(budget.include(1, 0), Err(-22));
    assert_eq!(budget.include(0, 1), Err(-22));
    assert_eq!(budget.include(usize::MAX, 0), Err(-22));
    assert_eq!((budget.entries, budget.names, budget.content), full);
    let mut count = NamespaceSize::default();
    for _ in 0..MAX_INPUT_ENTRIES {
        assert_eq!(count.include(2, 0), Ok(()));
    }
    assert_eq!(count.include(2, 0), Err(-22));
}
#[test]
fn metadata_only_open_does_not_consume_a_descriptor() {
    let file = InputEntry {
        path: b"/meta".to_vec(),
        mode: 0o100444,
        uid: 65534,
        gid: 65534,
        size: 0,
        bytes: None,
        complete: false,
    };
    let mut fs = FileSystem::from_entries(vec![file.clone()]).unwrap();
    let before = fs.free_descriptors;
    assert_eq!(fs.stat(b"/meta").unwrap().size, 0);
    assert_eq!(fs.open(b"/meta", 0), Err(UNAVAILABLE));
    assert_eq!(fs.free_descriptors, before);
    let mut empty = FileSystem::from_entries(vec![InputEntry {
        bytes: Some(Vec::new()),
        ..file
    }])
    .unwrap();
    assert_eq!(empty.open(b"/meta", 0), Ok(3));
    assert_eq!(empty.read(3, 1), Ok(Vec::new()));
}
