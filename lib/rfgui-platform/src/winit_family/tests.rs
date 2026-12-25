use super::*;

#[test]
fn windows_of_windows() {
    let mut family = Family::default();
    family.add(1, None, false);
    family.add(2, None, false);
    family.add(3, Some(1), false);
    family.add(4, Some(1), true);
    family.add(5, Some(4), true);
    assert_eq!([1, 4, 5, 2, 3].map(|id| family.dialog_over(id)), {
        [Some(5), Some(5), None, None, None]
    });
    assert_eq!(family.with_owned(1), [1, 3, 4, 5]);
    assert_eq!((family.root(5), family.root(2)), (1, 2));
    assert_eq!([3, 4].map(|id| family.blocked_by(id)), [None, Some(1)]);
    family.remove(5);
    assert_eq!(family.dialog_over(1), Some(4));
}
