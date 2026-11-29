use super::*;

#[test]
fn moving_puts_a_task_between_two_or_makes_room() {
    let queue = vec![
        (1024, "t000a".to_owned()),
        (2048, "t000b".to_owned()),
        (2049, "t000c".to_owned()),
    ];
    assert_eq!(place_rank(&queue, Some("t000b")), (1536, Vec::new()));
    assert_eq!(
        place_rank(&queue, Some("t000a")),
        (1024 - RANK_SPACING, Vec::new()),
        "first"
    );
    assert_eq!(
        place_rank(&queue, None),
        (2049 + RANK_SPACING, Vec::new()),
        "last"
    );
    let (rank, shifted) = place_rank(&queue, Some("t000c"));
    assert_eq!(rank, 2049);
    assert_eq!(shifted, [("t000c".to_owned(), 2049 + RANK_SPACING)]);
    assert!(rank > 2048 && rank < shifted[0].1, "between its neighbors");
}
