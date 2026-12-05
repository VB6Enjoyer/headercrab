//! The XMP packet of a JPG (RDF/XML). Windows keeps Title, Tags, Authors and
//! Rating here as well as in EXIF, and reads this first.
//!
//! Editing works by splicing the original text: the properties for the
//! fields being saved are cut out (elements and attributes alike) and one
//! new `rdf:Description` with the new values is added. Everything else in
//! the packet, including other programs' data, stays byte for byte.

use std::ops::Range;

use headercrab_core::{rating, Error, Field, Metadata, Result};
use quick_xml::escape::{escape, resolve_predefined_entity};
use quick_xml::events::attributes::Attribute;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;
use quick_xml::{NsReader, XmlVersion};

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const MS_PHOTO: &str = "http://ns.microsoft.com/photo/1.0/";

/// The properties we read and write.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Prop {
    /// dc:title
    Title,
    /// dc:description (Windows writes the title here too)
    Description,
    /// dc:subject (keywords)
    Tags,
    /// dc:creator
    Authors,
    /// xmp:Rating (0–5)
    Rating,
    /// MicrosoftPhoto:Rating (1–99)
    MsRating,
    /// MicrosoftPhoto:LastKeywordXMP
    MsKeywords,
}

impl Prop {
    fn of(ns: &str, local: &str) -> Option<Prop> {
        Some(match (ns, local) {
            (DC, "title") => Prop::Title,
            (DC, "description") => Prop::Description,
            (DC, "subject") => Prop::Tags,
            (DC, "creator") => Prop::Authors,
            (XMP, "Rating") => Prop::Rating,
            (MS_PHOTO, "Rating") => Prop::MsRating,
            (MS_PHOTO, "LastKeywordXMP") => Prop::MsKeywords,
            _ => return None,
        })
    }

    /// The properties that store a field.
    fn for_field(field: Field) -> &'static [Prop] {
        match field {
            Field::Title => &[Prop::Title, Prop::Description],
            Field::Rating => &[Prop::Rating, Prop::MsRating],
            Field::Tags => &[Prop::Tags, Prop::MsKeywords],
            Field::Authors => &[Prop::Authors],
            Field::Subject | Field::Comment => &[],
        }
    }
}

/// Does XMP store this field at all?
pub fn stores(field: Field) -> bool {
    !Prop::for_field(field).is_empty()
}

/// What the packet says, for each property that's present.
#[derive(Default, Debug)]
pub struct XmpFields {
    pub title: Option<String>,
    pub tags: Option<Vec<String>>,
    pub authors: Option<Vec<String>>,
    /// Stars (xmp:Rating); -1 means "rejected".
    pub rating: Option<i32>,
    /// MicrosoftPhoto:Rating, 1–99.
    pub rating_percent: Option<u32>,
}

fn damaged(err: impl std::fmt::Display) -> Error {
    Error::Backend(format!("the file's XMP metadata can't be read ({err})"))
}

/// The namespace of a resolved name, as text ("" if unbound).
fn ns_text(ns: &ResolveResult) -> String {
    match ns {
        ResolveResult::Bound(ns) => String::from_utf8_lossy(ns.as_ref()).into_owned(),
        _ => String::new(),
    }
}

/// The managed properties stored as attributes of an rdf:Description,
/// with their values.
fn attribute_props(reader: &NsReader<&[u8]>, e: &BytesStart) -> Vec<(Prop, String)> {
    e.attributes()
        .flatten()
        .filter_map(|attr| {
            let (ns, local) = reader.resolver().resolve_attribute(attr.key);
            let prop = Prop::of(&ns_text(&ns), &String::from_utf8_lossy(local.as_ref()))?;
            Some((
                prop,
                attr.normalized_value(XmlVersion::Implicit1_0)
                    .ok()?
                    .into_owned(),
            ))
        })
        .collect()
}

pub fn read(xml: &str) -> Result<XmpFields> {
    let mut reader = NsReader::from_reader(xml.as_bytes());
    let mut fields = XmpFields::default();
    // Element names from the root down to the current element.
    let mut stack: Vec<(String, String)> = Vec::new();
    // The property being read, the depth it started at, and its contents.
    let mut current: Option<(Prop, usize)> = None;
    let mut items: Vec<(Option<String>, String)> = Vec::new();
    let mut li_lang: Option<Option<String>> = None;
    let mut text = String::new();

    let store =
        |fields: &mut XmpFields, prop: Prop, items: &[(Option<String>, String)], text: &str| {
            let values: Vec<String> = if items.is_empty() {
                vec![text.trim().to_string()]
            } else {
                items.iter().map(|(_, v)| v.clone()).collect()
            };
            match prop {
                Prop::Title => {
                    let title = items
                        .iter()
                        .find(|(lang, _)| lang.as_deref() == Some("x-default"))
                        .or(items.first())
                        .map_or(text.trim(), |(_, v)| v.as_str());
                    fields.title = Some(title.to_string());
                }
                Prop::Tags => fields.tags = Some(crate::text::unique(values)),
                Prop::Authors => fields.authors = Some(crate::text::unique(values)),
                Prop::Rating => {
                    fields.rating = values[0]
                        .trim()
                        .parse::<f32>()
                        .ok()
                        .map(|r| r.round() as i32);
                }
                Prop::MsRating => fields.rating_percent = values[0].trim().parse().ok(),
                Prop::Description | Prop::MsKeywords => {}
            }
        };

    loop {
        let (ns, event) = reader.read_resolved_event().map_err(damaged)?;
        let ns = ns_text(&ns);
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                let is_empty = matches!(event, Event::Empty(_));
                let parent_is_description = stack
                    .last()
                    .is_some_and(|(pns, plocal)| pns == RDF && plocal == "Description");
                if ns == RDF && local == "Description" {
                    for (prop, value) in attribute_props(&reader, e) {
                        store(&mut fields, prop, &[], &value);
                    }
                }
                if current.is_none() && parent_is_description {
                    if let Some(prop) = Prop::of(&ns, &local) {
                        if is_empty {
                            store(&mut fields, prop, &[], "");
                        } else {
                            current = Some((prop, stack.len()));
                            items.clear();
                            text.clear();
                        }
                    }
                } else if current.is_some() && ns == RDF && local == "li" && !is_empty {
                    let lang = e
                        .attributes()
                        .flatten()
                        .find(|a| a.key.as_ref() == b"xml:lang")
                        .and_then(|a| {
                            a.normalized_value(XmlVersion::Implicit1_0)
                                .ok()
                                .map(|v| v.into_owned())
                        });
                    li_lang = Some(lang);
                    text.clear();
                }
                if !is_empty {
                    stack.push((ns, local));
                }
            }
            Event::Text(t) if current.is_some() => text.push_str(&t.decode().map_err(damaged)?),
            Event::CData(t) if current.is_some() => text.push_str(&t.decode().map_err(damaged)?),
            Event::GeneralRef(r) if current.is_some() => {
                if r.is_char_ref() {
                    if let Ok(Some(c)) = r.resolve_char_ref() {
                        text.push(c);
                    }
                } else if let Some(s) = resolve_predefined_entity(&r.decode().map_err(damaged)?) {
                    text.push_str(s);
                }
            }
            Event::End(_) => {
                let (ens, elocal) = stack.pop().unwrap_or_default();
                if ens == RDF && elocal == "li" {
                    if let Some(lang) = li_lang.take() {
                        items.push((lang, text.trim().to_string()));
                        text.clear();
                    }
                } else if let Some((prop, depth)) = current {
                    if stack.len() == depth {
                        store(&mut fields, prop, &items, &text);
                        current = None;
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(fields)
}

/// Returns the packet with `fields` set to their values in `metadata`.
/// With no `existing` packet, makes a new one.
pub fn write(existing: Option<&str>, metadata: &Metadata, fields: &[Field]) -> Result<String> {
    let removing: Vec<Prop> = fields
        .iter()
        .flat_map(|&f| Prop::for_field(f).iter().copied())
        .collect();
    let Some(xml) = existing else {
        let description = new_description("", metadata, fields);
        return Ok(new_packet(&description));
    };

    let mut reader = NsReader::from_reader(xml.as_bytes());
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut stack: Vec<(String, String)> = Vec::new();
    // While cutting out a property element: the depth it started at and where.
    let mut skipping: Option<(usize, usize)> = None;
    // The rdf:Description being read, so it can be dropped if nothing is
    // left in it once the properties are cut out.
    let mut desc: Option<Desc> = None;
    let mut about: Option<String> = None;
    let mut rdf_end: Option<usize> = None;

    loop {
        let before = reader.buffer_position() as usize;
        let (ns, event) = reader.read_resolved_event().map_err(damaged)?;
        let ns = ns_text(&ns);
        let after = reader.buffer_position() as usize;

        if let Some((depth, start)) = skipping {
            match event {
                Event::Start(_) => stack.push(Default::default()),
                Event::End(_) => {
                    stack.pop();
                    if stack.len() == depth {
                        edits.push((start..after, String::new()));
                        skipping = None;
                    }
                }
                Event::Eof => return Err(damaged("unexpected end")),
                _ => {}
            }
            continue;
        }

        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                let is_empty = matches!(event, Event::Empty(_));
                let parent = stack
                    .last()
                    .map(|(pns, plocal)| (pns.as_str(), plocal.as_str()));
                if parent == Some((RDF, "Description"))
                    && Prop::of(&ns, &local).is_some_and(|p| removing.contains(&p))
                {
                    if is_empty {
                        edits.push((before..after, String::new()));
                    } else {
                        skipping = Some((stack.len(), before));
                        stack.push((ns, local));
                    }
                    continue;
                }
                if ns == RDF && local == "Description" && parent == Some((RDF, "RDF")) {
                    if about.is_none() {
                        about = e
                            .attributes()
                            .flatten()
                            .find(|a| is_about(&reader, a))
                            .and_then(|a| {
                                a.normalized_value(XmlVersion::Implicit1_0)
                                    .ok()
                                    .map(|v| v.into_owned())
                            });
                    }
                    let edits_from = edits.len();
                    let keep = keeps_attributes(&reader, e, &removing);
                    if is_empty && !keep {
                        edits.push((before..after, String::new()));
                    } else if attribute_props(&reader, e)
                        .iter()
                        .any(|(p, _)| removing.contains(p))
                    {
                        edits.push((before..after, rebuild_tag(&reader, e, is_empty, &removing)?));
                    }
                    if !is_empty {
                        desc = Some(Desc {
                            start: before,
                            depth: stack.len(),
                            edits_from,
                            keep,
                        });
                    }
                } else if let Some(d) = &mut desc {
                    d.keep = true;
                }
                if !is_empty {
                    stack.push((ns, local));
                }
            }
            Event::Text(ref t) if !t.iter().all(u8::is_ascii_whitespace) => {
                if let Some(d) = &mut desc {
                    d.keep = true;
                }
            }
            Event::CData(_) | Event::GeneralRef(_) => {
                if let Some(d) = &mut desc {
                    d.keep = true;
                }
            }
            Event::End(_) => {
                let (ens, elocal) = stack.pop().unwrap_or_default();
                if let Some(d) = desc.take_if(|d| d.depth == stack.len()) {
                    if !d.keep {
                        edits.truncate(d.edits_from);
                        edits.push((d.start..after, String::new()));
                    }
                }
                if ens == RDF && elocal == "RDF" && rdf_end.is_none() {
                    rdf_end = Some(before);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    let at = rdf_end.ok_or_else(|| damaged("no rdf:RDF element"))?;
    let description = new_description(about.as_deref().unwrap_or(""), metadata, fields);
    if !description.is_empty() {
        edits.push((at..at, description));
    }
    edits.sort_by_key(|(range, _)| range.start);
    let mut out = String::with_capacity(xml.len() + 1024);
    let mut last = 0;
    for (range, replacement) in edits {
        out.push_str(&xml[last..range.start]);
        out.push_str(&replacement);
        last = range.end;
    }
    out.push_str(&xml[last..]);
    Ok(out)
}

/// An rdf:Description being edited.
struct Desc {
    start: usize,
    depth: usize,
    /// How many edits were queued before it started.
    edits_from: usize,
    /// Whether anything is left in it after the cuts.
    keep: bool,
}

fn is_about(reader: &NsReader<&[u8]>, attr: &Attribute) -> bool {
    let (ns, local) = reader.resolver().resolve_attribute(attr.key);
    ns_text(&ns) == RDF && local.as_ref() == b"about"
}

/// Whether an rdf:Description start tag carries anything beyond namespace
/// declarations, rdf:about and the properties being replaced.
fn keeps_attributes(reader: &NsReader<&[u8]>, e: &BytesStart, removing: &[Prop]) -> bool {
    e.attributes().flatten().any(|attr| {
        let key = attr.key.as_ref();
        if key == b"xmlns" || key.starts_with(b"xmlns:") || is_about(reader, &attr) {
            return false;
        }
        let (ns, local) = reader.resolver().resolve_attribute(attr.key);
        !Prop::of(&ns_text(&ns), &String::from_utf8_lossy(local.as_ref()))
            .is_some_and(|p| removing.contains(&p))
    })
}

/// An rdf:Description start tag without the attributes being replaced.
fn rebuild_tag(
    reader: &NsReader<&[u8]>,
    e: &BytesStart,
    is_empty: bool,
    removing: &[Prop],
) -> Result<String> {
    let mut tag = format!("<{}", String::from_utf8_lossy(e.name().as_ref()));
    for attr in e.attributes() {
        let attr = attr.map_err(damaged)?;
        let (ns, local) = reader.resolver().resolve_attribute(attr.key);
        let prop = Prop::of(&ns_text(&ns), &String::from_utf8_lossy(local.as_ref()));
        if prop.is_some_and(|p| removing.contains(&p)) {
            continue;
        }
        let value = attr
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(damaged)?;
        tag.push_str(&format!(
            " {}=\"{}\"",
            String::from_utf8_lossy(attr.key.as_ref()),
            escape(value.as_ref())
        ));
    }
    tag.push_str(if is_empty { "/>" } else { ">" });
    Ok(tag)
}

/// An rdf:Description holding the new values of `fields`, or "" if all of
/// them are empty.
fn new_description(about: &str, m: &Metadata, fields: &[Field]) -> String {
    let li = |items: &[String]| -> String {
        items
            .iter()
            .map(|i| format!("<rdf:li>{}</rdf:li>", escape(i.as_str())))
            .collect()
    };
    let mut props = String::new();
    for &field in fields {
        match field {
            Field::Title => {
                if let Some(title) = &m.title {
                    let alt = format!(
                        "<rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt>",
                        escape(title.as_str())
                    );
                    props.push_str(&format!("<dc:title>{alt}</dc:title>"));
                    props.push_str(&format!("<dc:description>{alt}</dc:description>"));
                }
            }
            Field::Rating => {
                if let Ok(Some(percent)) = rating::stars_to_windows(m.rating) {
                    props.push_str(&format!(
                        "<xmp:Rating>{}</xmp:Rating><MicrosoftPhoto:Rating>{percent}</MicrosoftPhoto:Rating>",
                        m.rating
                    ));
                }
            }
            Field::Tags if !m.tags.is_empty() => {
                let bag = format!("<rdf:Bag>{}</rdf:Bag>", li(&m.tags));
                props.push_str(&format!("<dc:subject>{bag}</dc:subject>"));
                props.push_str(&format!(
                    "<MicrosoftPhoto:LastKeywordXMP>{bag}</MicrosoftPhoto:LastKeywordXMP>"
                ));
            }
            Field::Authors if !m.authors.is_empty() => {
                props.push_str(&format!(
                    "<dc:creator><rdf:Seq>{}</rdf:Seq></dc:creator>",
                    li(&m.authors)
                ));
            }
            _ => {}
        }
    }
    if props.is_empty() {
        return String::new();
    }
    format!(
        "<rdf:Description rdf:about=\"{}\" xmlns:rdf=\"{RDF}\" xmlns:dc=\"{DC}\" \
         xmlns:xmp=\"{XMP}\" xmlns:MicrosoftPhoto=\"{MS_PHOTO}\">{props}</rdf:Description>",
        escape(about)
    )
}

/// A complete packet around one description, with room to grow in place.
fn new_packet(description: &str) -> String {
    let padding = format!("{}\n", " ".repeat(100)).repeat(20);
    format!(
        "<?xpacket begin='\u{feff}' id='W5M0MpCehiHzreSzNTczkc9d'?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\">{description}</rdf:RDF></x:xmpmeta>\n\
         {padding}<?xpacket end='w'?>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Windows wrote for a file (trimmed).
    const WINDOWS: &str = r#"<?xpacket begin='' id='W5M0MpCehiHzreSzNTczkc9d'?><x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="uuid:faf5bdd5-ba3d-11da-ad31-d33d75182f1b" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title><rdf:Alt xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:li xml:lang="x-default">Title &amp; ñ 日本</rdf:li></rdf:Alt>
			</dc:title></rdf:Description><rdf:Description rdf:about="uuid:faf5bdd5-ba3d-11da-ad31-d33d75182f1b" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:subject><rdf:Bag xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:li>Tag One</rdf:li><rdf:li>Tag Two</rdf:li></rdf:Bag>
			</dc:subject><dc:creator><rdf:Seq xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:li>Auth A</rdf:li></rdf:Seq>
			</dc:creator></rdf:Description><rdf:Description rdf:about="uuid:faf5bdd5-ba3d-11da-ad31-d33d75182f1b" xmlns:xmp="http://ns.adobe.com/xap/1.0/"><xmp:Rating>4</xmp:Rating></rdf:Description><rdf:Description rdf:about="uuid:faf5bdd5-ba3d-11da-ad31-d33d75182f1b" xmlns:MicrosoftPhoto="http://ns.microsoft.com/photo/1.0/"><MicrosoftPhoto:Rating>75</MicrosoftPhoto:Rating></rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end='w'?>"#;

    #[test]
    fn reads_what_windows_writes() {
        let f = read(WINDOWS).unwrap();
        assert_eq!(f.title.as_deref(), Some("Title & ñ 日本"));
        assert_eq!(f.tags.unwrap(), ["Tag One", "Tag Two"]);
        assert_eq!(f.authors.unwrap(), ["Auth A"]);
        assert_eq!(f.rating, Some(4));
        assert_eq!(f.rating_percent, Some(75));
    }

    #[test]
    fn reads_attribute_style_properties() {
        let xml = format!(
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="{RDF}"><rdf:Description rdf:about="" xmlns:xmp="{XMP}" xmp:Rating="3"/></rdf:RDF></x:xmpmeta>"#
        );
        assert_eq!(read(&xml).unwrap().rating, Some(3));
    }

    #[test]
    fn editing_replaces_only_the_fields_saved() {
        let m = Metadata {
            title: Some("New <title>".into()),
            tags: vec!["Smug".into()],
            ..Default::default()
        };
        let out = write(Some(WINDOWS), &m, &[Field::Title, Field::Tags]).unwrap();
        let f = read(&out).unwrap();
        assert_eq!(f.title.as_deref(), Some("New <title>"));
        assert_eq!(f.tags.unwrap(), ["Smug"]);
        // Untouched: authors and rating.
        assert_eq!(f.authors.unwrap(), ["Auth A"]);
        assert_eq!(f.rating, Some(4));
        // The new description reuses the packet's rdf:about.
        assert!(out.contains("rdf:about=\"uuid:faf5bdd5-ba3d-11da-ad31-d33d75182f1b\" xmlns:rdf"));
    }

    #[test]
    fn clearing_removes_elements_and_attributes() {
        let xml = WINDOWS.replace(
            r#"xmlns:xmp="http://ns.adobe.com/xap/1.0/">"#,
            r#"xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="2">"#,
        );
        let out = write(
            Some(&xml),
            &Metadata::default(),
            &[Field::Rating, Field::Authors],
        )
        .unwrap();
        let f = read(&out).unwrap();
        assert_eq!(f.rating, None);
        assert_eq!(f.rating_percent, None);
        assert_eq!(f.authors, None);
        assert_eq!(f.title.as_deref(), Some("Title & ñ 日本"));
    }

    #[test]
    fn a_new_packet_reads_back() {
        let m = Metadata {
            title: Some("T".into()),
            rating: 5,
            authors: vec!["A".into(), "B".into()],
            ..Default::default()
        };
        let out = write(None, &m, &Field::ALL).unwrap();
        let f = read(&out).unwrap();
        assert_eq!(f.title.as_deref(), Some("T"));
        assert_eq!(f.rating, Some(5));
        assert_eq!(f.rating_percent, Some(99));
        assert_eq!(f.authors.unwrap(), ["A", "B"]);
        assert_eq!(f.tags, None);
    }

    #[test]
    fn broken_xml_is_an_error() {
        assert!(write(
            Some("<x:xmpmeta><rdf:RDF>"),
            &Metadata::default(),
            &[Field::Title]
        )
        .is_err());
    }
}
