use super::*;
use crate::api::{AppError, CategoryRejectReason, ParamValue};

const D: &str = "C:\\Users\\me\\Downloads";

fn defaults() -> Categories {
    Categories::default()
}

fn param<'a>(err: &'a AppError, key: &str) -> Option<&'a ParamValue> {
    err.params.as_ref().and_then(|p| p.get(key))
}

fn s(value: &str) -> Option<ParamValue> {
    Some(ParamValue::Str(value.to_owned()))
}

fn with_video(extensions: &[&str]) -> Categories {
    let mut c = defaults();
    c.items.video.extensions = extensions.iter().map(|e| (*e).to_owned()).collect();
    c
}

fn reason(err: &AppError) -> Option<&ParamValue> {
    assert_eq!(param(err, "field").cloned(), s("categories"));
    param(err, "reason")
}

#[test]
fn classify_by_extension_in_table_order() {
    let c = defaults();
    assert_eq!(classify("movie.MP4", &c), CategoryId::Video);
    assert_eq!(classify("a.tar.gz", &c), CategoryId::Archives);
    assert_eq!(classify("setup.exe", &c), CategoryId::Programs);
    assert_eq!(classify("show/season 1/ep.mkv", &c), CategoryId::Video);
    for name in ["noext", "name.", ".hidden", "", ".", "a.unknownext"] {
        assert_eq!(classify(name, &c), CategoryId::Other, "{name:?}");
    }
}

#[test]
fn hostile_names_classify_by_extension_only_and_never_reach_the_dir() {
    let c = defaults();
    let long = format!("{}.mp4", "a".repeat(296));
    let video = [
        "..\\..\\evil.mp4",
        "C:\\Windows\\x.mp4",
        "\\\\srv\\s\\x.mp4",
        "a\0b\u{1}.mp4",
        "CON.mp4",
        long.as_str(),
    ];
    for name in video {
        assert_eq!(classify(name, &c), CategoryId::Video, "{name:?}");
    }
    for name in ["a.mp4\\..\\x", "x.mp4:ads", "x.mp\0", "x.mp4 ", "x.мр4"] {
        assert_eq!(classify(name, &c), CategoryId::Other, "{name:?}");
    }
    assert_eq!(
        category_dir(D, CategoryId::Video, None),
        format!("{D}\\Video")
    );
    assert_eq!(
        category_dir("C:\\Dl\\", CategoryId::Other, None),
        "C:\\Dl\\Other"
    );
    assert_eq!(
        category_dir("C:/Dl/", CategoryId::Audio, None),
        "C:/Dl\\Audio"
    );
}

#[test]
fn normalize_ext_rules() {
    assert_eq!(normalize_ext(".MP4").as_deref(), Some("mp4"));
    assert_eq!(normalize_ext("7z").as_deref(), Some("7z"));
    assert_eq!(normalize_ext("abcdefghij").as_deref(), Some("abcdefghij"));
    for bad in [
        "",
        ".",
        "..mp4",
        "a/b",
        "a\\b",
        "*",
        "mp 4",
        "abcdefghijk",
        "mp4:",
        "мр4",
    ] {
        assert_eq!(normalize_ext(bad), None, "{bad:?}");
    }
}

#[test]
fn defaults_validate_and_entries_are_normalized() {
    assert_eq!(validate(&defaults()).unwrap(), defaults());
    let stored = validate(&with_video(&[".MP4", "Mkv"])).unwrap();
    assert_eq!(stored.items.video.extensions, ["mp4", "mkv"]);
    assert!(validate(&with_video(&[])).is_ok(), "an empty list is valid");
}

#[test]
fn bad_entries_are_invalid_extension_with_index() {
    for bad in ["", ".", "a/b", "a\\b", "*", "mp 4", "abcdefghijk"] {
        let err = validate(&with_video(&["mkv", bad])).unwrap_err();
        assert_eq!(reason(&err).cloned(), s("invalid_extension"), "{bad:?}");
        assert_eq!(param(&err, "category").cloned(), s("video"));
        assert_eq!(param(&err, "index"), Some(&ParamValue::Int(1)));
        assert_eq!(param(&err, "extension"), None, "never the raw entry");
    }
    let mut other = defaults();
    other.items.other.extensions = vec!["xyz".to_owned()];
    let err = validate(&other).unwrap_err();
    assert_eq!(reason(&err).cloned(), s("invalid_extension"));
    assert_eq!(param(&err, "category").cloned(), s("other"));
}

#[test]
fn too_many_entries_are_rejected() {
    let mut c = defaults();
    c.items.audio.extensions = (0..101).map(|n| format!("x{n}")).collect();
    let err = validate(&c).unwrap_err();
    assert_eq!(reason(&err).cloned(), s("too_many"));
    assert_eq!(param(&err, "category").cloned(), s("audio"));
    c.items.audio.extensions.pop();
    assert!(validate(&c).is_ok(), "100 entries are fine");
}

#[test]
fn duplicates_name_the_earlier_holder() {
    let mut c = defaults();
    c.items.audio.extensions.push(".MP4".to_owned());
    let err = validate(&c).unwrap_err();
    assert_eq!(reason(&err).cloned(), s("duplicate"));
    assert_eq!(param(&err, "category").cloned(), s("audio"));
    assert_eq!(param(&err, "extension").cloned(), s("mp4"));
    assert_eq!(param(&err, "otherCategory").cloned(), s("video"));
    let index = i64::try_from(c.items.audio.extensions.len() - 1).unwrap();
    assert_eq!(param(&err, "index"), Some(&ParamValue::Int(index)));

    let err = validate(&with_video(&["mp4", "MP4"])).unwrap_err();
    assert_eq!(param(&err, "otherCategory").cloned(), s("video"));
    assert_eq!(param(&err, "index"), Some(&ParamValue::Int(1)));
}

#[test]
fn folder_overrides_must_be_local_absolute() {
    let bad = [
        "\\\\srv\\share",
        "\\\\?\\C:\\x",
        "\\\\.\\C:\\x",
        "C:x",
        "x\\y",
        "C:\\a\\..\\b",
        "C:\\a\\.\\b",
        "C:\\CON\\x",
        "C:\\a\\b:ads",
        "\\rooted",
        "",
    ];
    for folder in bad {
        let mut c = defaults();
        c.items.images.folder = Some(folder.to_owned());
        let err = validate(&c).unwrap_err();
        assert_eq!(reason(&err).cloned(), s("invalid_folder"), "{folder:?}");
        assert_eq!(param(&err, "category").cloned(), s("images"));
        let leaks = err.params.iter().flatten().any(|(k, v)| {
            !matches!(k.as_str(), "field" | "reason" | "category")
                || *v == ParamValue::Str(folder.into())
        });
        assert!(!leaks, "params carry no path: {folder:?}");
    }
    let mut ok = defaults();
    ok.items.images.folder = Some("D:\\Media\\Pics".to_owned());
    let stored = validate(&ok).unwrap();
    let folder = stored.items.images.folder.as_deref();
    assert_eq!(folder, Some("D:\\Media\\Pics"));
    assert_eq!(
        category_dir(D, CategoryId::Images, folder),
        "D:\\Media\\Pics"
    );
}

#[test]
fn wire_strings_match_the_serde_form() {
    for b in &BUILTIN {
        assert_eq!(serde_json::to_value(b.id).unwrap(), b.id.as_str());
        assert_eq!(id_str(b.id), b.id.as_str());
    }
    let reasons = [
        CategoryRejectReason::InvalidExtension,
        CategoryRejectReason::Duplicate,
        CategoryRejectReason::TooMany,
        CategoryRejectReason::InvalidFolder,
    ];
    for r in reasons {
        assert_eq!(serde_json::to_value(r).unwrap(), r.as_str());
    }
}
