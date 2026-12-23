use super::{Element, Text};

/// Every node allocates one of these. The macOS allocator hands out blocks
/// of set sizes, so growing past the limit costs each node a larger block.
/// Box state that few nodes hold, alone or in a `Rare` group.
#[test]
fn host_nodes_fit_their_allocation_size() {
    assert!(size_of::<Element>() <= 1024, "{}", size_of::<Element>());
    assert!(size_of::<Text>() <= 448, "{}", size_of::<Text>());
}
