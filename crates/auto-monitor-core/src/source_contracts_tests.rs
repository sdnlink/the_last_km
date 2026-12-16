use super::*;

#[test]
fn supported_headers_preserve_original_bytes_and_directives() {
    let examples: Vec<(&str, &[u8])> = vec![
        ("app.py", b"def value():\n return \"\"\"\n# content\n\"\"\"\n"),
        ("app.py", b"\xef\xbb\xbf#!/usr/bin/python3\n# coding: utf-8\ndef value(): pass\n"),
        ("app.py", b"# note\n# coding: utf-8\ndef value(): pass\n"),
        ("app.rb", b"# coding: utf-8\ndef value; end\n"),
        ("app.sh", b"#!/bin/sh\nvalue() { :; }\n"),
        ("script", b"#!/usr/bin/env python3\nprint(1)\n"),
        ("app.rs", b"#![allow(dead_code)]\nfn value() {}\n"),
        ("app.rs", b"\xef\xbb\xbf#!/bin/rust-script\nfn value() {}\n"),
        ("app.rs", b"fn value() { let x = r#\"\n// content\n\"#; }\n"),
        ("app.cpp", b"// continued\\\nint hidden;\n"),
        ("app.lua", b"local text = [[\n-- content\n]]\n"),
        ("app.css", b"body { color: red; }\n"),
        ("app.html", b"<!doctype html>\n<p/>\n"),
        ("app.xml", b"<?xml version=\"1.0\"?>\n<value/>\n"),
        ("app.php", b"<?php\nfunction value() {}\n"),
        ("app.php", b"#!/usr/bin/env php\n<?php\nfunction value() {}\n"),
    ];
    for (name, source) in examples {
        let before = inspect_contracts(source, name).unwrap().0;
        let line = marker(source, name, "value", "preserve input and output").unwrap();
        let offset = layout(source, name).unwrap().2;
        let mut candidate = source[..offset].to_vec();
        candidate.extend_from_slice(format!("{line}\n{line}\n").as_bytes());
        candidate.extend_from_slice(&source[offset..]);
        let (after, lines) = inspect_contracts(&candidate, name).unwrap();
        assert_eq!(before, after, "{name}");
        assert_eq!(lines, vec![line.clone(), line]);
        candidate.extend_from_slice(b"changed");
        assert_ne!(before, inspect_contracts(&candidate, name).unwrap().0);
    }
}

#[test]
fn invalid_layout_and_comment_injections_are_rejected() {
    let invalid: Vec<(&str, &[u8])> = vec![
        ("app.unknown", b"code"), ("script", b"print(1)"), ("app.py", b"\xff"),
        ("app.sh", b"#!/bin/sh"), ("app.py", b"# coding: utf-8"),
        ("app.php", b"<?php function x() {}\n"), ("app.php", b"<?php"),
        ("app.xml", b"<?xml\nversion=\"1.0\"?>"), ("app.xml", b"<?xml version=\"1.0\"?>"),
        ("app.rs", b"// AM-CONTRACT value: missing newline"),
        ("app.css", b"/* AM-CONTRACT value: missing closing\n"),
    ];
    for (name, source) in invalid { assert!(inspect_contracts(source, name).is_err(), "{name}"); }
    for comment in ["bad\0text", "bad\rtext", "bad\ntext", "bad\u{85}text", "bad\u{2028}text", "bad\u{2029}text", "tail\\", "tail??/", "coding=utf8"] {
        assert!(marker(b"def value(): pass\n", "app.py", "value", comment).is_err(), "{comment:?}");
    }
    assert!(marker(b"body{}\n", "app.css", "value", "close */ inject").is_err());
    assert!(marker(b"<p/>\n", "app.html", "value", "bad--comment").is_err());
    for (id, comment) in [("", "text"), ("value", " ")] { assert!(marker(b"fn value() {}\n", "app.rs", id, comment).is_err()); }
}

#[test]
fn string_contents_and_original_continuations_cannot_be_normalized_away() {
    for (name, source, old, new) in [
        ("app.py", "def value():\n return \"\"\"\n# before\n\"\"\"\n", "# before", "# changed"),
        ("app.rs", "fn value() { let x = r#\"\n// before\n\"#; }\n", "// before", "// changed"),
        ("app.py", "# old comment\ndef value(): pass\n", "# old", "# changed"),
    ] { assert_ne!(inspect_contracts(source.as_bytes(), name).unwrap().0, inspect_contracts(source.replace(old,new).as_bytes(),name).unwrap().0); }
    for (name, source) in [("app.sh", "#!/bin/sh\nvalue() { :; }\n"), ("app.py", "# coding: utf-8\ndef value(): pass\n")] {
        let line = marker(source.as_bytes(),name,"value","text").unwrap();
        assert_ne!(inspect_contracts(source.as_bytes(),name).unwrap().0, inspect_contracts(format!("{line}\n{source}").as_bytes(),name).unwrap().0);
    }
    let source = "// continued\\\nint hidden;\n";
    let line = marker(source.as_bytes(), "app.cpp", "value", "text").unwrap();
    let changed = source.replacen('\n', &format!("\n{line}\n"), 1);
    assert_ne!(inspect_contracts(source.as_bytes(),"app.cpp").unwrap().0,inspect_contracts(changed.as_bytes(),"app.cpp").unwrap().0);
    assert!(inspect_contracts(changed.as_bytes(),"app.cpp").unwrap().1.is_empty());
}

#[test]
fn actual_interpreter_and_php_close_tag_boundaries() {
    for source in ["#!/usr/bin/env -S node --conditions=python\nconsole.log(1);\n", "#!/usr/bin/env -S", "#!\n", "#!/usr/bin/env\n", "#!/usr/bin/env -u python node\n", "#!/usr/bin/env \"unclosed\n"] {
        assert!(inspect_contracts(source.as_bytes(),"script").is_err(),"{source}");
    }
    for source in ["#!/usr/bin/python3.12 -O\nprint(1)\n", "#!/usr/bin/env -S python3 -O\nprint(1)\n", "#!/usr/bin/env NAME=value python3\nprint(1)\n"] {
        assert!(marker(source.as_bytes(),"script","value","text").unwrap().starts_with("# AM-CONTRACT"));
    }
    assert!(marker(b"<?php\nfunction value(){}\n","app.php","value","?> injected HTML").is_err());
}
