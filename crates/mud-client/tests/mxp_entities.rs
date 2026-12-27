use mud_client::Session;
use mud_core::Attr;

fn setup() -> Session {
    let mut s = Session::new("entities", ".".as_ref()).unwrap();
    s.connect("example.invalid", 4000);
    s.receive(b"\xff\xfb\x5b").unwrap();
    s.take_output();
    s
}

#[test]
fn entity_values_keep_case_format_and_literal_markup_across_reads() {
    let mut s = setup();
    s.lua
        .load(r#"tempRegexTrigger("^Port:",function() seen=line end)"#)
        .exec()
        .unwrap();
    for chunk in "\x1b[1z<!ENTITY Docks_1 'Sea 🌊 <BR> &copy; &Docks_1;'>Port: <B>&DOCKS_1;</B>\n"
        .as_bytes()
        .chunks(1)
    {
        s.receive(chunk).unwrap();
    }
    let line = "Port: Sea 🌊 <BR> &copy; &Docks_1;";
    assert_eq!(s.take_display(), format!("{line}\n"));
    assert_eq!(s.lua.globals().get::<String>("seen").unwrap(), line);
    assert!(s.take_output().is_empty());
    let w = s.profile.windows.borrow();
    let row = &w.main.buffer.lines[0];
    assert_eq!(row.text.len(), row.format.len());
    assert!(row.format[6..].iter().all(|c| c.flags.contains(Attr::BOLD)));
}

#[test]
fn definitions_require_secure_mode_and_follow_negotiation_lifetime() {
    let mut s = setup();
    s.receive(b"<!EN hero Rogue>&hero;\n\x1b[4z<!EN hero Bard><!EN hero Rogue>&hero;\n")
        .unwrap();
    assert_eq!(s.take_display(), "&hero;\nBard\n");
    s.receive(b"\x1b[6z<!EN hero Mage>&hero;\n<!EN HERO delete>&hero;\n")
        .unwrap();
    assert_eq!(s.take_display(), "Mage\n&hero;\n");
    s.receive(b"\x1b[7z\x1b[4z<!EN hero Monk>&hero;\n\x1b[0z&hero;\n")
        .unwrap();
    assert_eq!(s.take_display(), "&hero;\nMonk\n");
    s.receive(b"\xff\xfc\x5b\xff\xfb\x5b&hero;\n").unwrap();
    assert_eq!(s.take_display(), "&hero;\n");
}

#[test]
fn declarations_cannot_override_builtins_or_expand_without_bounds() {
    let mut s = setup();
    let word = "A".repeat(256);
    s.receive(
        format!(
            "\x1b[1z<!EN amp bogus><!EN x '{word}'><!EN x '{word}x'><!EN x 'bad\tcontrol'>&amp;{}\n&x;\n",
            "&x;".repeat(17)
        )
        .as_bytes(),
    )
    .unwrap();
    assert_eq!(s.take_display(), format!("&{}&x;\n{word}\n", word.repeat(16)));
    for i in 0..128 {
        s.receive(format!("\x1b[1z<!EN k{i} ok>").as_bytes()).unwrap();
    }
    s.receive(b"&k126; &k127;\n\x1b[1z<!EN x '' DELETE><!EN k127 now>&k127;\n\x1b[3z&k127;\n")
        .unwrap();
    assert_eq!(s.take_display(), "ok &k127;\nnow\n&k127;\n");
}

#[test]
fn resets_do_not_replenish_the_same_line_expansion_budget() {
    let mut s = setup();
    let word = "A".repeat(256);
    let wire = format!(
        "\x1b[1z<!EN x '{word}'>{}\x1b[3z\x1b[1z<!EN y yes>&y;\n&y;\n",
        "&x;".repeat(16)
    );
    s.receive(wire.as_bytes()).unwrap();
    assert_eq!(s.take_display(), format!("{}&y;\nyes\n", word.repeat(16)));
}

#[test]
fn list_updates_append_duplicates_and_remove_one_exact_item() {
    let mut s = setup();
    let input = concat!(
        "\x1b[6z<!ENTITY crew 'Captain 🌊' ADD><!EN CREW scout add><!EN Crew 'Captain 🌊' Add>&crew;\n",
        "<!EN crew 'captain 🌊' REMOVE><!EN crew 'Captain 🌊' remove>&crew;\n",
        "<!EN crew scout REMOVE><!EN crew 'Captain 🌊' REMOVE>[&crew;]\n",
        "<!EN crew Bard ADD>&crew;\n",
        "<!EN crew 'red|gold|green'><!EN crew gold REMOVE>&crew;\n",
        "<!EN crew 'red|green' REMOVE>&crew;\n",
        "<!EN crew DELETE>&crew;\n",
    );
    for byte in input.as_bytes() {
        s.receive(&[*byte]).unwrap();
    }
    assert_eq!(
        s.take_display(),
        "Captain 🌊|scout|Captain 🌊\nscout|Captain 🌊\n[]\nBard\nred|green\nred|green\n&crew;\n"
    );
    assert!(s.take_output().is_empty());
}

#[test]
fn list_updates_require_secure_mode_and_a_value() {
    let mut s = setup();
    s.receive(b"\x1b[1z<!EN team red><!EN missing blue REMOVE><!EN amp blue ADD>&missing; &amp;\n")
        .unwrap();
    s.receive(b"<!EN team red REMOVE><!EN team blue ADD>&team;\n").unwrap();
    s.receive(b"\x1b[6z<!EN team ADD><!EN team REMOVE><!EN team '' ADD><!EN team '' REMOVE>&team;\n")
        .unwrap();
    s.receive(b"<!EN team 'blue' BAD><!EN team 'blue' REMOVE ADD>&team;\n<!EN team>[&team;]\n")
        .unwrap();
    assert_eq!(s.take_display(), "&missing; &\nred\nred\nred\n[]\n");
}

#[test]
fn list_capacity_includes_separators_and_counts_utf16_units() {
    let mut s = setup();
    let word = "x".repeat(253);
    let wire = format!(
        "\x1b[6z<!EN crew '{word}'><!EN crew '🌊' ADD><!EN crew x ADD>&crew;\n<!EN crew '{word}' REMOVE>&crew;\n"
    );
    s.receive(wire.as_bytes()).unwrap();
    assert_eq!(s.take_display(), format!("{word}|🌊\n🌊\n"));
}

#[test]
fn quoted_list_operations_are_values_and_publication_is_ignored() {
    let mut s = setup();
    s.receive(b"\x1b[6z<!EN action 'DELETE' PRIVATE><!EN action 'Remove' ADD>&action;\n")
        .unwrap();
    s.receive(b"<!EN action 'DELETE' REMOVE><!EN action 'add' ADD><!EN action unsafe PUBLISH>&action;\n")
        .unwrap();
    assert_eq!(s.take_display(), "DELETE|Remove\nRemove|add\n");
    assert!(s.take_output().is_empty());
}
