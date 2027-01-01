use super::*;
use iced::futures::StreamExt as _;

/// The messages `task` sends, once it is done.
fn messages(task: Task<Message>) -> Vec<Message> {
    let Some(stream) = iced_runtime::task::into_stream(task) else {
        return Vec::new();
    };
    iced::futures::executor::block_on(stream.collect::<Vec<_>>())
        .into_iter()
        .filter_map(|action| match action {
            iced_runtime::Action::Output(message) => Some(message),
            _ => None,
        })
        .collect()
}

/// True while `pid` is this process's child, a zombie included.
fn is_our_child(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .is_ok_and(|status| status.contains(&format!("\nPPid:\t{}\n", std::process::id())))
}

#[test]
fn the_opener_leaves_no_zombie() {
    for program in ["true", "false"] {
        let child = Command::new(program).spawn().unwrap();
        let pid = child.id();
        let failed = wait_in_background(child, REPORT_WITHIN).blocking_recv();
        assert_eq!(failed.is_ok(), program == "false", "{program}");
        assert!(!is_our_child(pid), "{program} was not waited for");
    }
}

#[test]
fn only_a_quick_failure_is_reported() {
    let run = |program, within| messages(open(program, "x".as_ref(), LINK_FAILED, within)).len();
    assert_eq!(run("false", REPORT_WITHIN), 1);
    assert_eq!(run("/nonexistent/opener", REPORT_WITHIN), 1);
    assert_eq!(run("true", REPORT_WITHIN), 0);
    assert_eq!(run("false", Duration::ZERO), 0, "the browser closed later");
}

/// The opener fails in tests, so each way to open a link ends in a toast.
#[test]
fn a_link_that_does_not_open_says_so() {
    let url = "https://crew.example/profile/edit".to_string();
    let vision = crate::vision_size_notice::Msg::OpenProfile(url.clone());
    for message in [
        Message::OpenUpdate(url.clone()),
        Message::Report(crate::report::ReportMessage::OpenMyReports(url.clone())),
        Message::OverviewPage(crate::overview_page::Msg::VisionSize(vision)),
    ] {
        let (_dir, mut app) = crate::fixtures::test_app();
        app.toast = None;
        let sent = messages(app.update(message.clone()));
        assert_eq!(sent.len(), 1, "{message:?}");
        for message in sent {
            let _ = app.update(message);
        }
        assert_eq!(app.toast.as_deref(), Some(LINK_FAILED), "{message:?}");
    }
}

#[test]
fn a_picture_that_does_not_open_says_so() {
    let sent = messages(picture(Path::new("/tmp/scoreboard.png")));
    assert!(matches!(&sent[..], [Message::OpenFailed(text)] if text == PICTURE_FAILED));
}
