use super::*;

fn read(document: &str) -> Result<Vec<Element>, String> {
    elements(document.as_bytes(), &["a", "b", "testClass", "testMethod"])
}

fn element(name: &str, attributes: &[(&str, &str)], parent: Option<usize>) -> Element {
    Element {
        name: name.to_owned(),
        attributes: attributes
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        parent,
    }
}

#[test]
fn elements_come_in_their_order_with_the_element_around_them() {
    let document = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<a xmlns=\"https://xml.phpunit.de/testSuite\">\n <testClass name=\"Tests\\Unit\\XTest\" file=\"x\">\n  <testMethod id=\"1\"/>\n  <testMethod id=\"2\"></testMethod>\n </testClass>\n <b/>\n</a>\n";
    assert_eq!(
        read(document),
        Ok(vec![
            element("a", &[("xmlns", "https://xml.phpunit.de/testSuite")], None),
            element(
                "testClass",
                &[("name", "Tests\\Unit\\XTest"), ("file", "x")],
                Some(0)
            ),
            element("testMethod", &[("id", "1")], Some(1)),
            element("testMethod", &[("id", "2")], Some(1)),
            element("b", &[], Some(0)),
        ])
    );
    assert_eq!(read("<a/>"), Ok(vec![element("a", &[], None)]));
    assert_eq!(read("<a></a>"), Ok(vec![element("a", &[], None)]));
}

#[test]
fn an_attribute_is_found_by_its_name() {
    let found = element(
        "a",
        &[("class", "X"), ("classname", "Y"), ("name", "")],
        None,
    );
    assert_eq!(found.attribute("class"), Some("X"));
    assert_eq!(found.attribute("classname"), Some("Y"));
    assert_eq!(found.attribute("name"), Some(""));
    assert_eq!(found.attribute("file"), None);
}

/// The names of tests hold every character that a person can type.
#[test]
fn entities_in_a_value_are_decoded() {
    let document = "<a b=\"it says &quot;&lt;b&gt; &amp;amp; c&quot; &apos;d&apos; &#x2192; &#10;&#xe9;=/ →\"/>";
    assert_eq!(
        read(document).expect("a document")[0].attribute("b"),
        Some("it says \"<b> &amp; c\" 'd' → \né=/ →")
    );
}

/// The text of a failure is not needed, but it has to be text.
#[test]
fn text_inside_of_an_element_is_left_out() {
    let document = "<a>\n <b>FAILED > 'a' &lt;b&gt; ]]&gt; &#13; \"c\" = /\n</b> </a>";
    assert_eq!(
        read(document),
        Ok(vec![element("a", &[], None), element("b", &[], Some(0))])
    );
}

#[test]
fn a_document_that_is_cut_off_is_refused() {
    assert_eq!(elements(b"", &["a"]), Err("it is empty".to_owned()));
    for (document, why) in [
        (" \n", "it is empty"),
        ("<?xml version=\"1.0\"", "it ends inside of a tag"),
        ("<?xml version=\"1.0\"?>\n", "it has no element"),
        ("<a", "it ends inside of a tag"),
        ("<a b=\"", "it ends inside of a tag"),
        ("<a>", "it ends inside of <a>"),
        ("<a><b></b>", "it ends inside of <a>"),
        ("<a><b>", "it ends inside of <b>"),
        ("<a><b/></a", "it ends inside of a tag"),
        ("<a>&amp</a>", "an entity has no end"),
    ] {
        assert_eq!(read(document), Err(why.to_owned()), "{document}");
    }
}

#[test]
fn a_document_that_these_programs_do_not_write_is_refused() {
    for (document, why) in [
        ("<c/>", "unknown element <c>"),
        ("<a><c/></a>", "unknown element <c>"),
        ("<A/>", "unknown element <A>"),
        ("<ab/>", "unknown element <ab>"),
        ("<!-- a --><a/>", "unknown element <!-->"),
        ("<a><![CDATA[b]]></a>", "unknown element <![CDATA[b]]>"),
        ("<!DOCTYPE a><a/>", "unknown element <!DOCTYPE>"),
        ("<a><?b c?></a>", "unknown element <?b>"),
        ("<a></b>", "</b> closes <a>"),
        ("<a><b></a></b>", "</a> closes <b>"),
        ("<a/></a>", "</a> closes nothing"),
        ("</a>", "</a> closes nothing"),
        ("<a/><b/>", "it has something outside of its first element"),
        ("<a/>b", "it has something outside of its first element"),
        ("b<a/>", "it has something outside of its first element"),
        ("b", "it has something outside of its first element"),
        ("<a/>b<b/>", "it has something outside of its first element"),
        ("<a>&nbsp;</a>", "unknown entity &nbsp;"),
        ("<a b=\"&c;\"/>", "unknown entity &c;"),
        ("<a b=\"&;\"/>", "unknown entity &;"),
        ("<a>&#;</a>", "unknown entity &#;"),
        ("<a>&#x;</a>", "unknown entity &#x;"),
        ("<a>&#xD800;</a>", "unknown entity &#xD800;"),
        ("<a>&#+65;</a>", "unknown entity &#+65;"),
        ("<a>&#x+41;</a>", "unknown entity &#x+41;"),
        ("<a>&#99999999999;</a>", "unknown entity &#99999999999;"),
        ("<a b/>", "the attributes of <a> cannot be read"),
        ("<a b=c/>", "the attributes of <a> cannot be read"),
        ("<a b='c'/>", "the attributes of <a> cannot be read"),
        ("<a b=\"c/>", "the attributes of <a> cannot be read"),
        ("<a =\"c\"/>", "the attributes of <a> cannot be read"),
        ("<a b c=\"d\"/>", "the attributes of <a> cannot be read"),
        ("<a b=\"c\" d/>", "the attributes of <a> cannot be read"),
    ] {
        assert_eq!(read(document), Err(why.to_owned()), "{document}");
    }
    assert_eq!(
        elements(b"<a b=\"\xff\"/>", &["a"]),
        Err("it is not UTF-8".to_owned())
    );
}
