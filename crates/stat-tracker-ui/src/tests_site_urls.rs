//! Every website address the app builds from the Website URL, with and
//! without a slash or a space at its end.

#[test]
fn the_apps_website_addresses_have_no_double_slash() {
    for url in [
        "https://crew.example",
        "https://crew.example/",
        " https://crew.example// ",
    ] {
        assert_eq!(
            crate::report::create_url(url).unwrap(),
            "https://crew.example/api/stat-reports"
        );
        assert_eq!(
            crate::report::my_reports_url(url).unwrap(),
            "https://crew.example/reports"
        );
        assert_eq!(
            crate::setup_guide::site_link_url(url).unwrap(),
            "https://crew.example/link"
        );
        assert_eq!(
            crate::seasons::seasons_url_from_server(url),
            "https://crew.example/api/public/seasons"
        );
        assert_eq!(
            crate::vision_size_notice::profile_url(url).unwrap(),
            "https://crew.example/profile/edit"
        );
        let line = crate::training_card::where_to_change(url);
        assert!(
            line.contains(" https://crew.example/profile/edit."),
            "{line}"
        );
    }
}
