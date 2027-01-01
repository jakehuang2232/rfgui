use super::*;

#[test]
fn harmful_urls_are_not_handed_over() {
    for url in ["file:///etc/passwd", "javascript:alert(1)", "no scheme"] {
        assert!(!open(OpenTarget::Url(url.into())), "{url}");
    }
}
