//! 验证搜索范围：title 只命中标题，full 额外命中正文。
use gzhmubox::service::App;

fn temp_home(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("gzhmubox-scope-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn title_scope_ignores_body_only_hits() {
    let home = temp_home("t");
    let app = App::new(home.clone()).unwrap();
    // 一条标题命中、一条只有正文命中
    {
        let store = app.store.lock().unwrap();
        let items = vec![
            gzhmubox::parser::Item {
                site: "www".into(),
                title: "关于重修考试的通知".into(),
                url: "https://x/1".into(),
                day: chrono::NaiveDate::from_ymd_opt(2026, 10, 1),
            },
            gzhmubox::parser::Item {
                site: "www".into(),
                title: "关于课程安排的通知".into(),
                url: "https://x/2".into(),
                day: chrono::NaiveDate::from_ymd_opt(2026, 10, 2),
            },
        ];
        store.save_items(&items).unwrap();
        store
            .save_bodies(&[("https://x/2".to_string(), "本学期重修课程请按时报名".to_string())])
            .unwrap();
    }

    let by_title = app.query("", 0, "重修", 100, "title").unwrap();
    assert_eq!(by_title.len(), 1, "标题范围只应命中 1 条");
    assert!(by_title[0].title.contains("重修"));

    let by_full = app.query("", 0, "重修", 100, "full").unwrap();
    assert_eq!(by_full.len(), 2, "全文范围应命中 2 条");
    let with_snip = by_full.iter().find(|v| v.url == "https://x/2").unwrap();
    assert!(!with_snip.snip.is_empty(), "正文命中的那条应带片段");

    let _ = std::fs::remove_dir_all(&home);
}
