use super::*;

#[test]
fn the_edge_under_the_pointer() {
    use Edge::*;
    let at = |x, y| at((x, y), (200., 100.), 2.);
    assert_eq!([at(12., 12.), at(187., 87.)], [None; 2]);
    let edges = [at(11., 50.), at(188., 50.), at(100., 0.), at(100., 99.)];
    assert_eq!(edges, [Left, Right, Top, Bottom].map(Some));
    let corners = [at(0., 0.), at(199., 5.), at(5., 99.), at(190., 90.)];
    assert_eq!(
        corners,
        [TopLeft, TopRight, BottomLeft, BottomRight].map(Some)
    );
}
