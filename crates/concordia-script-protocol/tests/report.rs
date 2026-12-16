//! M21 21.58: the report paths scripts may write, the user-folder listing their writes change, the
//! save cache carrying both, and the machine facts' logged payload.

use concordia_script_protocol::report::{
    MAX_DEPTH, MachineFacts, ReportOp, UserFiles, check_report_path, check_user_path,
};
use concordia_script_protocol::save::{SaveCache, SaveOp};

#[test]
fn only_relative_paths_under_reports_are_writable() {
    for ok in ["reports/a.txt", "reports/run-1/screenshot.png", "reports"] {
        check_report_path(ok).unwrap();
    }
    check_user_path("saves/0/slot.sav.ron").unwrap();
    let deep = ["d"; MAX_DEPTH + 1].join("/");
    let long = format!("reports/{}", "x".repeat(300));
    for bad in [
        "",
        "/abs",
        "../up",
        "reports/../up",
        "reports/./x",
        "reports\\x",
        "C:/x",
        "reports//x",
        "reports/a b",
        deep.as_str(),
        long.as_str(),
    ] {
        assert!(check_user_path(bad).is_err(), "{bad:?}");
    }
    let e = check_report_path("saves/0/x.sav.ron").unwrap_err();
    assert!(e.contains("only under reports/"), "{e}");
    let big = ReportOp::Write {
        path: "reports/big".into(),
        bytes: vec![0; (16 << 20) + 1],
    };
    assert!(big.check().unwrap_err().contains("bytes"));
}

#[test]
fn writes_change_the_listing_and_conflicts_are_refused() {
    let mut files = UserFiles::default();
    files.insert("saves/0/s.sav.ron", false);
    let ops = [
        ReportOp::MakeDir {
            path: "reports/run".into(),
        },
        ReportOp::Write {
            path: "reports/run/info.txt".into(),
            bytes: vec![1],
        },
        ReportOp::Copy {
            from: "saves/0/s.sav.ron".into(),
            to: "reports/run/s.sav.ron".into(),
        },
        ReportOp::Capture {
            path: "reports/run/shot.png".into(),
        },
    ];
    for op in &ops {
        files.apply(op).unwrap();
    }
    let names: Vec<(String, bool)> = files
        .list("reports/run")
        .unwrap()
        .into_iter()
        .map(|e| (e.name, e.dir))
        .collect();
    assert_eq!(
        names,
        [
            ("info.txt".to_owned(), false),
            ("s.sav.ron".to_owned(), false),
            ("shot.png".to_owned(), false),
        ]
    );
    assert!(files.is_dir("reports") && files.exists("reports/run/shot.png"));
    let missing = ReportOp::Copy {
        from: "logs/none.log".into(),
        to: "reports/run/none.log".into(),
    };
    assert!(files.apply(&missing).unwrap_err().contains("not a file"));
    let over_dir = ReportOp::Write {
        path: "reports/run".into(),
        bytes: vec![],
    };
    assert!(files.apply(&over_dir).unwrap_err().contains("folder"));
    let under_file = ReportOp::MakeDir {
        path: "reports/run/info.txt/x".into(),
    };
    assert!(files.apply(&under_file).unwrap_err().contains("is a file"));
    assert!(
        files.list("reports/run/info.txt").is_err(),
        "a file lists nothing"
    );
}

#[test]
fn the_save_cache_applies_report_ops_and_names_them() {
    let mut cache = SaveCache::default();
    let op = SaveOp::Report(ReportOp::Write {
        path: "reports/x.txt".into(),
        bytes: b"hi".to_vec(),
    });
    assert_eq!(op.name(), "report-write");
    cache.apply(&op).unwrap();
    assert!(cache.files.exists("reports/x.txt"));
    let bad = SaveOp::Report(ReportOp::MakeDir {
        path: "../x".into(),
    });
    assert!(cache.apply(&bad).is_err());
}

#[test]
fn machine_facts_round_trip_through_their_payload() {
    let facts = MachineFacts {
        os: "Linux".into(),
        os_version: "Ubuntu 26.04 LTS".into(),
        cpu: "Some CPU @ 3.0GHz".into(),
        gpu: "Some GPU".into(),
    };
    assert_eq!(MachineFacts::from_payload(&facts.payload()).unwrap(), facts);
    assert!(MachineFacts::from_payload("not json").is_err());
}
