const EXPECTED_DISCLAIMER: &str = "Disclaimer: This project is an independent, unofficial tool and is not affiliated with, endorsed by, or sponsored by Microsoft Corporation. Microsoft and Excel are trademarks of Microsoft Corporation.";

#[test]
fn test_readme_contains_exact_disclaimer() {
    let readme = include_str!("../README.md");
    assert!(
        readme.contains(EXPECTED_DISCLAIMER),
        "README.md must contain exact disclaimer"
    );
}

#[test]
fn test_web_app_footer_contains_exact_disclaimer() {
    let html = include_str!("../index.html");
    let start = html
        .find("<footer")
        .expect("index.html must contain a <footer> element");
    let end = html[start..]
        .find("</footer>")
        .expect("index.html must close </footer>");
    let footer_html = &html[start..start + end];
    assert!(
        footer_html.contains(EXPECTED_DISCLAIMER),
        "index.html <footer> must contain exact disclaimer"
    );
}

#[test]
fn test_ui_constant_matches_exact_disclaimer() {
    assert_eq!(excel_cleaner::ui::DISCLAIMER_TEXT, EXPECTED_DISCLAIMER);
}
