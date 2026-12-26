//! PDF security inspection, metadata scrubbing, and verified redaction helpers.

use lopdf::{Document, Object, content::Content};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum SecurityError {
    #[error("Security operation failed: {0}")]
    Failed(String),
    #[error("Redaction verification failed: sensitive text still present")]
    RedactionIncomplete,
}

pub type Result<T> = std::result::Result<T, SecurityError>;

/// Permissions granted to a PDF user password.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PdfPermissions {
    pub allow_print: bool,
    pub allow_copy: bool,
    pub allow_modify: bool,
    pub allow_annotate: bool,
    pub allow_fill_forms: bool,
}

impl Default for PdfPermissions {
    fn default() -> Self {
        Self {
            allow_print: true,
            allow_copy: false,
            allow_modify: false,
            allow_annotate: true,
            allow_fill_forms: true,
        }
    }
}

/// Encrypt a PDF with separate user and owner passwords.
pub fn encrypt_pdf_with_password(
    pdf_bytes: &[u8],
    user_password: &str,
    owner_password: &str,
    perms: PdfPermissions,
) -> Result<Vec<u8>> {
    if user_password.is_empty() || owner_password.is_empty() {
        return Err(SecurityError::Failed("passwords must be non-empty".into()));
    }
    let mut doc =
        Document::load_mem(pdf_bytes).map_err(|e| SecurityError::Failed(e.to_string()))?;
    if !doc.trailer.has(b"ID") {
        doc.trailer.set(
            "ID",
            Object::Array(vec![
                Object::string_literal(b"RustBatPDFSecurity"),
                Object::string_literal(b"RustBatPDFSecurity"),
            ]),
        );
    }
    let mut permissions = lopdf::Permissions::empty();
    for (allowed, permission) in [
        (perms.allow_print, lopdf::Permissions::PRINTABLE),
        (perms.allow_copy, lopdf::Permissions::COPYABLE),
        (perms.allow_modify, lopdf::Permissions::MODIFIABLE),
        (perms.allow_annotate, lopdf::Permissions::ANNOTABLE),
        (perms.allow_fill_forms, lopdf::Permissions::FILLABLE),
    ] {
        if allowed {
            permissions |= permission;
        }
    }
    let state = lopdf::EncryptionState::try_from(lopdf::EncryptionVersion::V2 {
        document: &doc,
        owner_password,
        user_password,
        key_length: 128,
        permissions,
    })
    .map_err(|e| SecurityError::Failed(e.to_string()))?;
    doc.encrypt(&state)
        .map_err(|e| SecurityError::Failed(e.to_string()))?;
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| SecurityError::Failed(e.to_string()))?;
    Ok(out)
}

/// Decrypt a password-protected PDF and return an unencrypted PDF.
pub fn decrypt_pdf_with_password(pdf_bytes: &[u8], password: &str) -> Result<Vec<u8>> {
    if password.is_empty() {
        return Err(SecurityError::Failed("password must be non-empty".into()));
    }
    // The memory reader must receive the password while it loads object streams;
    // calling `decrypt` after a passwordless load leaves those objects unavailable.
    let mut doc =
        Document::load_mem_with_options(pdf_bytes, lopdf::LoadOptions::with_password(password))
            .map_err(|e| SecurityError::Failed(e.to_string()))?;
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| SecurityError::Failed(e.to_string()))?;
    Ok(out)
}

/// Summary of potentially risky active content in a PDF.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SecurityReport {
    pub encrypted: bool,
    pub has_javascript: bool,
    pub has_launch_action: bool,
    pub has_embedded_files: bool,
    pub has_metadata_stream: bool,
    pub encryption_method: Option<String>,
    pub permissions: Option<i64>,
}

/// Pages containing content that text-only redaction cannot safely inspect.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RedactionRiskReport {
    pub pages_with_images: Vec<u32>,
    pub pages_with_composite_fonts: Vec<u32>,
}

/// Report page-level image and Type 0 font risks for text redaction.
#[must_use]
pub fn inspect_redaction_risks(doc: &Document) -> RedactionRiskReport {
    let mut report = RedactionRiskReport::default();
    for (number, page_id) in doc.get_pages() {
        let Ok(page) = doc.get_dictionary(page_id) else {
            continue;
        };
        let resources = page
            .get(b"Resources")
            .ok()
            .and_then(|o| resolve_object(doc, o))
            .and_then(|o| o.as_dict().ok());
        let Some(resources) = resources else { continue };
        if let Some(xobjects) = resources
            .get(b"XObject")
            .ok()
            .and_then(|o| resolve_object(doc, o))
            .and_then(|o| o.as_dict().ok())
            && xobjects
                .iter()
                .any(|(_, value)| has_subtype(doc, value, b"Image"))
        {
            report.pages_with_images.push(number);
        }
        if let Some(fonts) = resources
            .get(b"Font")
            .ok()
            .and_then(|o| resolve_object(doc, o))
            .and_then(|o| o.as_dict().ok())
            && fonts
                .iter()
                .any(|(_, value)| has_subtype(doc, value, b"Type0"))
        {
            report.pages_with_composite_fonts.push(number);
        }
    }
    report
}

fn resolve_object<'a>(doc: &'a Document, object: &'a Object) -> Option<&'a Object> {
    match object {
        Object::Reference(id) => doc.get_object(*id).ok(),
        value => Some(value),
    }
}

fn has_subtype(doc: &Document, object: &Object, subtype: &[u8]) -> bool {
    let Some(resolved) = resolve_object(doc, object) else {
        return false;
    };
    let dict = match resolved {
        Object::Stream(stream) => &stream.dict,
        Object::Dictionary(dict) => dict,
        _ => return false,
    };
    dict.get(b"Subtype")
        .and_then(Object::as_name)
        .is_ok_and(|name| name == subtype)
}

/// Inspect a PDF for encryption, JavaScript, launch actions, and attachments.
#[must_use]
pub fn inspect_security(doc: &Document) -> SecurityReport {
    let mut report = SecurityReport {
        encrypted: doc.is_encrypted(),
        encryption_method: doc
            .trailer
            .get(b"Encrypt")
            .ok()
            .map(|_| "PDF standard security handler".to_owned()),
        permissions: doc
            .trailer
            .get(b"Encrypt")
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_dict().ok())
            .and_then(|d| d.get(b"P").ok())
            .and_then(|o| o.as_i64().ok()),
        ..Default::default()
    };
    for obj in doc.objects.values() {
        if let Ok(dict) = obj.as_dict() {
            if dict.has(b"JS") || dict.has(b"JavaScript") {
                report.has_javascript = true;
            }
            if let Ok(s) = dict.get(b"S").and_then(|o| o.as_name())
                && s == b"Launch"
            {
                report.has_launch_action = true;
            }
            if dict.has(b"EmbeddedFiles") {
                report.has_embedded_files = true;
            }
            if let Ok(t) = dict.get(b"Type").and_then(|o| o.as_name())
                && t == b"Metadata"
            {
                report.has_metadata_stream = true;
            }
        }
    }
    report
}

/// Removes printable ASCII occurrences from text-showing operands, scrubs metadata, and saves a clean PDF.
pub fn redact_text_in_pdf(bytes: &[u8], needle: &str) -> Result<Vec<u8>> {
    redact_terms_in_pdf(bytes, &[needle])
}

/// Redact each printable ASCII term from page text, annotations, and metadata streams.
pub fn redact_terms_in_pdf(bytes: &[u8], needles: &[&str]) -> Result<Vec<u8>> {
    let encoded: Vec<Vec<u8>> = needles
        .iter()
        .map(|n| encode_winansi(n))
        .collect::<Option<_>>()
        .unwrap_or_default();
    if needles.is_empty() || encoded.len() != needles.len() || encoded.iter().any(Vec::is_empty) {
        return Err(SecurityError::Failed(
            "needles must be printable ASCII and non-empty".into(),
        ));
    }
    let mut doc = Document::load_mem(bytes).map_err(|e| SecurityError::Failed(e.to_string()))?;
    let mut matched = false;
    let pages: Vec<(u32, lopdf::ObjectId)> = doc.get_pages().into_iter().collect();
    for (_, page_id) in pages {
        let raw = doc.get_page_content(page_id);
        let mut content =
            Content::decode(&raw).map_err(|e| SecurityError::Failed(e.to_string()))?;
        let mut page_match = false;
        for op in &mut content.operations {
            if matches!(op.operator.as_str(), "Tj" | "TJ" | "'" | "\"") {
                if op.operator == "TJ" {
                    for needle in &encoded {
                        page_match |= scrub_split_tj(&mut op.operands, needle);
                    }
                    for needle in needles.iter().filter_map(|n| encode_utf16be(n)) {
                        page_match |= scrub_split_tj(&mut op.operands, &needle);
                    }
                }
                for operand in &mut op.operands {
                    for needle in &encoded {
                        page_match |= scrub_text_object(operand, needle);
                    }
                    for needle in needles.iter().filter_map(|n| encode_utf16be(n)) {
                        page_match |= scrub_text_object(operand, &needle);
                    }
                }
            }
        }
        if page_match {
            matched = true;
            let old_ids = page_content_ids(&doc, page_id);
            let encoded = content
                .encode()
                .map_err(|e| SecurityError::Failed(e.to_string()))?;
            let stream = doc.add_object(lopdf::Stream::new(lopdf::Dictionary::new(), encoded));
            doc.get_object_mut(page_id)
                .and_then(Object::as_dict_mut)
                .map_err(|e| SecurityError::Failed(e.to_string()))?
                .set("Contents", Object::Reference(stream));
            for id in old_ids {
                if !document_references(&doc, id) {
                    doc.objects.remove(&id);
                }
            }
        }
    }
    // Walk each page's Form XObject resource tree. A visited set protects malformed
    // PDFs whose forms reference themselves or each other.
    let mut visited_forms = std::collections::HashSet::new();
    let page_ids: Vec<_> = doc.get_pages().into_values().collect();
    for page_id in page_ids {
        let resources = doc
            .get_dictionary(page_id)
            .ok()
            .and_then(|page| page.get(b"Resources").ok())
            .cloned();
        if let Some(resources) = resources {
            let form_ids = form_xobject_ids(&doc, &resources);
            for form_id in form_ids {
                matched |=
                    scrub_form_tree(&mut doc, form_id, &encoded, needles, &mut visited_forms)?;
            }
        }
    }
    // Scrub annotation strings and Form XObject streams, including UTF-16BE text.
    for object in doc.objects.values_mut() {
        if let Object::Stream(stream) = object {
            let is_metadata = stream
                .dict
                .get(b"Type")
                .and_then(Object::as_name)
                .is_ok_and(|n| n == b"Metadata");
            if is_metadata {
                let mut data = stream.content.clone();
                for needle in encoded.iter().chain(
                    needles
                        .iter()
                        .filter_map(|n| encode_utf16be(n))
                        .collect::<Vec<_>>()
                        .iter(),
                ) {
                    matched |= scrub_bytes(&mut data, needle);
                }
                stream.set_content(data);
            }
        }
        matched |= scrub_annotation_contents(object, &encoded, needles);
    }
    if !matched {
        return Err(SecurityError::Failed("matching text was not found".into()));
    }
    scrub_metadata(&mut doc);
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| SecurityError::Failed(e.to_string()))?;
    for (needle, original) in encoded.iter().zip(needles) {
        verify_encoded_text_removed(&out, needle, original)?;
        if let Some(utf16) = encode_utf16be(original) {
            verify_encoded_text_removed(&out, &utf16, original)?;
        }
    }
    Ok(out)
}

fn form_xobject_ids(doc: &Document, resources: &Object) -> Vec<lopdf::ObjectId> {
    let Some(resources) = resolve_object(doc, resources).and_then(|o| o.as_dict().ok()) else {
        return Vec::new();
    };
    let Some(xobjects) = resources
        .get(b"XObject")
        .ok()
        .and_then(|o| resolve_object(doc, o))
        .and_then(|o| o.as_dict().ok())
    else {
        return Vec::new();
    };
    xobjects
        .iter()
        .filter_map(|(_, object)| {
            let id = object.as_reference().ok()?;
            has_subtype(doc, object, b"Form").then_some(id)
        })
        .collect()
}

fn scrub_form_tree(
    doc: &mut Document,
    id: lopdf::ObjectId,
    encoded: &[Vec<u8>],
    terms: &[&str],
    visited: &mut std::collections::HashSet<lopdf::ObjectId>,
) -> Result<bool> {
    if !visited.insert(id) {
        return Ok(false);
    }
    let nested = doc
        .get_object(id)
        .ok()
        .and_then(|object| object.as_stream().ok())
        .and_then(|stream| stream.dict.get(b"Resources").ok())
        .cloned()
        .map(|resources| form_xobject_ids(doc, &resources))
        .unwrap_or_default();
    let did_match = doc
        .get_object_mut(id)
        .ok()
        .and_then(|object| object.as_stream_mut().ok())
        .is_some_and(|stream| scrub_form_stream(stream, encoded, terms));
    let mut matched = did_match;
    for child in nested {
        matched |= scrub_form_tree(doc, child, encoded, terms, visited)?;
    }
    Ok(matched)
}

/// Redact content text and optionally remove document metadata.
pub fn redact_text_in_pdf_with_options(
    bytes: &[u8],
    needle: &str,
    scrub_info: bool,
) -> Result<Vec<u8>> {
    let Some(encoded_needle) = encode_winansi(needle) else {
        return Err(SecurityError::Failed(
            "needle must be printable ASCII and non-empty".into(),
        ));
    };
    if encoded_needle.is_empty() {
        return Err(SecurityError::Failed("needle must be non-empty".into()));
    }
    let mut doc = Document::load_mem(bytes).map_err(|e| SecurityError::Failed(e.to_string()))?;
    let pages: Vec<(u32, lopdf::ObjectId)> = doc.get_pages().into_iter().collect();
    let mut matched = false;
    for (_, page_id) in pages {
        let raw = doc.get_page_content(page_id);
        let mut content =
            Content::decode(&raw).map_err(|e| SecurityError::Failed(e.to_string()))?;
        let mut page_match = false;
        for op in &mut content.operations {
            if matches!(op.operator.as_str(), "Tj" | "TJ" | "'" | "\"") {
                if op.operator == "TJ" {
                    page_match |= scrub_split_tj(&mut op.operands, &encoded_needle);
                    if let Some(utf16) = encode_utf16be(needle) {
                        page_match |= scrub_split_tj(&mut op.operands, &utf16);
                    }
                }
                for operand in &mut op.operands {
                    page_match |= scrub_text_object(operand, &encoded_needle);
                    if let Some(utf16) = encode_utf16be(needle) {
                        page_match |= scrub_text_object(operand, &utf16);
                    }
                }
            }
        }
        if page_match {
            matched = true;
            let old_ids = page_content_ids(&doc, page_id);
            let encoded = content
                .encode()
                .map_err(|e| SecurityError::Failed(e.to_string()))?;
            let stream = doc.add_object(lopdf::Stream::new(lopdf::Dictionary::new(), encoded));
            doc.get_object_mut(page_id)
                .and_then(Object::as_dict_mut)
                .map_err(|e| SecurityError::Failed(e.to_string()))?
                .set("Contents", Object::Reference(stream));
            for id in old_ids {
                if !document_references(&doc, id) {
                    doc.objects.remove(&id);
                }
            }
        }
    }
    // Page annotation Contents are PDF strings and may be literal or hex strings.
    for object in doc.objects.values_mut() {
        if let Object::Stream(stream) = object
            && stream
                .dict
                .get(b"Subtype")
                .and_then(Object::as_name)
                .is_ok_and(|name| name == b"Form")
        {
            matched |= scrub_form_stream(stream, std::slice::from_ref(&encoded_needle), &[needle]);
        }
        matched |=
            scrub_annotation_contents(object, std::slice::from_ref(&encoded_needle), &[needle]);
    }
    if !matched {
        return Err(SecurityError::Failed("matching text was not found".into()));
    }
    if scrub_info {
        scrub_metadata(&mut doc);
    }
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| SecurityError::Failed(e.to_string()))?;
    verify_encoded_text_removed(&out, &encoded_needle, needle)?;
    if let Some(utf16) = encode_utf16be(needle) {
        verify_encoded_text_removed(&out, &utf16, needle)?;
    }
    Ok(out)
}

fn page_content_ids(doc: &Document, page_id: lopdf::ObjectId) -> Vec<lopdf::ObjectId> {
    doc.get_dictionary(page_id)
        .ok()
        .and_then(|page| page.get(b"Contents").ok())
        .map(|value| match value {
            Object::Reference(id) => vec![*id],
            Object::Array(items) => items
                .iter()
                .filter_map(|item| item.as_reference().ok())
                .collect(),
            _ => Vec::new(),
        })
        .unwrap_or_default()
}

fn document_references(doc: &Document, target: lopdf::ObjectId) -> bool {
    fn contains(object: &Object, target: lopdf::ObjectId) -> bool {
        match object {
            Object::Reference(id) => *id == target,
            Object::Array(items) => items.iter().any(|item| contains(item, target)),
            Object::Dictionary(dict) => dict.iter().any(|(_, item)| contains(item, target)),
            Object::Stream(stream) => stream.dict.iter().any(|(_, item)| contains(item, target)),
            _ => false,
        }
    }
    doc.objects.values().any(|object| contains(object, target))
        || doc
            .trailer
            .iter()
            .any(|(_, object)| contains(object, target))
}

fn scrub_text_object(object: &mut Object, needle: &[u8]) -> bool {
    match object {
        Object::String(bytes, _) => {
            let found = bytes.windows(needle.len()).any(|w| w == needle);
            if found {
                let mut at = 0;
                while at + needle.len() <= bytes.len() {
                    if bytes[at..at + needle.len()] == *needle {
                        bytes.drain(at..at + needle.len());
                    } else {
                        at += 1;
                    }
                }
            }
            found
        }
        Object::Array(items) => {
            let mut found = false;
            for item in items {
                found |= scrub_text_object(item, needle);
            }
            found
        }
        _ => false,
    }
}

fn scrub_split_tj(operands: &mut [Object], needle: &[u8]) -> bool {
    let Some(Object::Array(items)) = operands.first_mut() else {
        return false;
    };
    let mut bytes = Vec::new();
    let mut slots = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if let Object::String(value, _) = item {
            slots.push((index, bytes.len(), value.len()));
            bytes.extend_from_slice(value);
        }
    }
    if !bytes.windows(needle.len()).any(|w| w == needle) {
        return false;
    }
    let mut remove = vec![false; bytes.len()];
    let mut i = 0;
    while i + needle.len() <= bytes.len() {
        if bytes[i..i + needle.len()] == *needle {
            remove[i..i + needle.len()].fill(true);
            i += needle.len();
        } else {
            i += 1;
        }
    }
    for (index, start, len) in slots {
        if let Object::String(value, _) = &mut items[index] {
            let mut offset = 0;
            value.retain(|_| {
                let keep = !remove[start + offset];
                offset += 1;
                keep
            });
            debug_assert_eq!(offset, len);
        }
    }
    true
}

/// Remove Info dictionary and catalog XMP `/Metadata` entries from a PDF.
pub fn scrub_metadata(doc: &mut Document) {
    let info_id = doc
        .trailer
        .get(b"Info")
        .ok()
        .and_then(|o| o.as_reference().ok());
    doc.trailer.remove(b"Info");
    let metadata_id = doc
        .trailer
        .get(b"Root")
        .ok()
        .and_then(|o| o.as_reference().ok())
        .and_then(|root| {
            doc.get_object(root)
                .ok()?
                .as_dict()
                .ok()?
                .get(b"Metadata")
                .ok()?
                .as_reference()
                .ok()
        });
    if let Ok(root) = doc.trailer.get(b"Root").and_then(Object::as_reference)
        && let Ok(dict) = doc.get_object_mut(root).and_then(Object::as_dict_mut)
    {
        dict.remove(b"Metadata");
    }
    for id in [info_id, metadata_id].into_iter().flatten() {
        doc.objects.remove(&id);
    }
}

/// Remove active actions, embedded files, and document Info metadata from a PDF.
pub fn sanitize_document(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut doc = Document::load_mem(bytes).map_err(|e| SecurityError::Failed(e.to_string()))?;
    fn clean(obj: &mut Object) {
        match obj {
            Object::Dictionary(d) => {
                for key in [
                    b"JavaScript".as_slice(),
                    b"JS",
                    b"OpenAction",
                    b"AA",
                    b"Launch",
                    b"EmbeddedFiles",
                ] {
                    d.remove(key);
                }
                for (_, value) in d.iter_mut() {
                    clean(value);
                }
            }
            Object::Array(items) => {
                for item in items {
                    clean(item);
                }
            }
            Object::Stream(s) => {
                for key in [
                    b"JavaScript".as_slice(),
                    b"JS",
                    b"OpenAction",
                    b"AA",
                    b"Launch",
                    b"EmbeddedFiles",
                ] {
                    s.dict.remove(key);
                }
                for (_, value) in s.dict.iter_mut() {
                    clean(value);
                }
            }
            _ => {}
        }
    }
    for obj in doc.objects.values_mut() {
        clean(obj);
    }
    for key in [b"OpenAction".as_slice(), b"AA", b"JavaScript"] {
        doc.catalog_mut()
            .map_err(|e| SecurityError::Failed(e.to_string()))?
            .remove(key);
    }
    scrub_metadata(&mut doc);
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| SecurityError::Failed(e.to_string()))?;
    Ok(out)
}

fn scrub_bytes(bytes: &mut Vec<u8>, needle: &[u8]) -> bool {
    let found = bytes.windows(needle.len()).any(|w| w == needle);
    if found {
        let mut at = 0;
        while at + needle.len() <= bytes.len() {
            if bytes[at..at + needle.len()] == *needle {
                bytes.drain(at..at + needle.len());
            } else {
                at += 1;
            }
        }
    }
    found
}

fn scrub_annotation_contents(obj: &mut Object, needles: &[Vec<u8>], terms: &[&str]) -> bool {
    match obj {
        Object::Dictionary(d) => {
            let mut matched = false;
            if d.get(b"Type")
                .and_then(Object::as_name)
                .is_ok_and(|n| n == b"Annot")
                && let Ok(contents) = d.get_mut(b"Contents")
            {
                for needle in needles {
                    matched |= scrub_text_object(contents, needle);
                }
                for needle in terms.iter().filter_map(|term| encode_utf16be(term)) {
                    matched |= scrub_text_object(contents, &needle);
                }
            }
            matched
        }
        _ => false,
    }
}

fn scrub_form_stream(stream: &mut lopdf::Stream, encoded: &[Vec<u8>], terms: &[&str]) -> bool {
    let Ok(mut content) = Content::decode(&stream.content) else {
        return false;
    };
    let mut matched = false;
    for op in &mut content.operations {
        if !matches!(op.operator.as_str(), "Tj" | "TJ" | "'" | "\"") {
            continue;
        }
        if op.operator == "TJ" {
            for needle in encoded.iter().chain(
                terms
                    .iter()
                    .filter_map(|t| encode_utf16be(t))
                    .collect::<Vec<_>>()
                    .iter(),
            ) {
                matched |= scrub_split_tj(&mut op.operands, needle);
            }
        }
        for operand in &mut op.operands {
            for needle in encoded.iter().chain(
                terms
                    .iter()
                    .filter_map(|t| encode_utf16be(t))
                    .collect::<Vec<_>>()
                    .iter(),
            ) {
                matched |= scrub_text_object(operand, needle);
            }
        }
    }
    if matched && let Ok(bytes) = content.encode() {
        stream.set_content(bytes);
    }
    matched
}

fn encode_winansi(text: &str) -> Option<Vec<u8>> {
    text.chars()
        .map(|ch| {
            let c = ch as u32;
            Some(match c {
                0x20..=0x7e | 0xa0..=0xff => c as u8,
                0x20ac => 0x80,
                0x201a => 0x82,
                0x0192 => 0x83,
                0x201e => 0x84,
                0x2026 => 0x85,
                0x2020 => 0x86,
                0x2021 => 0x87,
                0x02c6 => 0x88,
                0x2030 => 0x89,
                0x0160 => 0x8a,
                0x2039 => 0x8b,
                0x0152 => 0x8c,
                0x017d => 0x8e,
                0x2018 => 0x91,
                0x2019 => 0x92,
                0x201c => 0x93,
                0x201d => 0x94,
                0x2022 => 0x95,
                0x2013 => 0x96,
                0x2014 => 0x97,
                0x02dc => 0x98,
                0x2122 => 0x99,
                0x0161 => 0x9a,
                0x203a => 0x9b,
                0x0153 => 0x9c,
                0x017e => 0x9e,
                0x0178 => 0x9f,
                _ => return None,
            })
        })
        .collect()
}

fn encode_utf16be(text: &str) -> Option<Vec<u8>> {
    let mut bytes = vec![0xfe, 0xff];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    Some(bytes)
}

fn verify_encoded_text_removed(bytes: &[u8], encoded: &[u8], text: &str) -> Result<()> {
    if bytes.windows(encoded.len()).any(|w| w == encoded) {
        return Err(SecurityError::RedactionIncomplete);
    }
    verify_text_removed(bytes, text)
}

/// Verify that a sensitive literal string is no longer present in extracted text or raw bytes.
pub fn verify_text_removed(doc_bytes: &[u8], needle: &str) -> Result<()> {
    let hay = String::from_utf8_lossy(doc_bytes);
    if !needle.is_empty() && hay.contains(needle) {
        return Err(SecurityError::RedactionIncomplete);
    }
    if let Ok(doc) = Document::load_mem(doc_bytes) {
        let pages: Vec<u32> = doc.get_pages().keys().copied().collect();
        if let Ok(extracted) = doc.extract_text(&pages)
            && extracted.contains(needle)
        {
            return Err(SecurityError::RedactionIncomplete);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustbat_pdf::create_test_pdf;

    #[test]
    fn password_encryption_round_trips_with_user_and_owner_passwords() {
        let original =
            create_test_pdf("Security title", &[("Heading", "Protected page text")]).unwrap();
        let encrypted = encrypt_pdf_with_password(
            &original,
            "user-secret",
            "owner-secret",
            PdfPermissions::default(),
        )
        .unwrap();
        assert!(Document::load_mem(&encrypted).unwrap().is_encrypted());
        assert!(
            Document::load_mem_with_options(
                &encrypted,
                lopdf::LoadOptions::with_password("wrong-password")
            )
            .is_err()
        );

        for password in ["user-secret", "owner-secret"] {
            let opened = Document::load_mem_with_options(
                &encrypted,
                lopdf::LoadOptions::with_password(password),
            )
            .unwrap();
            assert!(!opened.is_encrypted());
            assert!(
                opened
                    .extract_text(&[1])
                    .unwrap_or_default()
                    .contains("Protected page text")
            );
        }

        let decrypted = decrypt_pdf_with_password(&encrypted, "user-secret").unwrap();
        let opened = Document::load_mem(&decrypted).unwrap();
        assert!(!opened.is_encrypted());
        assert!(
            opened
                .extract_text(&[1])
                .unwrap_or_default()
                .contains("Protected page text")
        );
        assert!(decrypt_pdf_with_password(&encrypted, "wrong-password").is_err());
    }

    #[test]
    fn password_encryption_rejects_empty_passwords() {
        let original = create_test_pdf("title", &[("Heading", "Body")]).unwrap();
        assert!(
            encrypt_pdf_with_password(&original, "", "owner-secret", PdfPermissions::default())
                .is_err()
        );
        assert!(
            encrypt_pdf_with_password(&original, "user-secret", "", PdfPermissions::default())
                .is_err()
        );
    }

    #[test]
    fn scrubs_metadata_and_verifies_redaction_check() {
        let bytes = create_test_pdf("Secret Title", &[("Public", "Safe body")]).unwrap();
        let mut doc = Document::load_mem(&bytes).unwrap();
        assert!(doc.trailer.has(b"Info"));
        scrub_metadata(&mut doc);
        assert!(!doc.trailer.has(b"Info"));
        assert!(verify_text_removed(&bytes, "NONEXISTENT_TOKEN").is_ok());
        assert!(verify_text_removed(&bytes, "Safe body").is_err());
    }

    #[test]
    fn redaction_survives_save_and_reload() {
        let bytes = create_test_pdf("Secret Title", &[("Secret", "Public")]).unwrap();
        let redacted = redact_text_in_pdf(&bytes, "Secret").unwrap();
        verify_text_removed(&redacted, "Secret").unwrap();
        let loaded = Document::load_mem(&redacted).unwrap();
        assert!(
            !loaded
                .extract_text(&[1])
                .unwrap_or_default()
                .contains("Secret")
        );
        assert!(!loaded.trailer.has(b"Info"));
    }

    #[test]
    fn redacts_form_xobject_text_and_literal_and_utf16_annotation_contents() {
        let bytes = create_test_pdf("title", &[("page", "ordinary")]).unwrap();
        let mut doc = Document::load_mem(&bytes).unwrap();
        let page_id = *doc.get_pages().values().next().unwrap();
        let form_content = Content {
            operations: vec![
                lopdf::content::Operation::new("BT", vec![]),
                lopdf::content::Operation::new("Tj", vec![Object::string_literal("FORMSECRET")]),
                lopdf::content::Operation::new("ET", vec![]),
            ],
        };
        let form_id = doc.add_object(lopdf::Stream::new(
            lopdf::Dictionary::from_iter([
                (b"Type".to_vec(), Object::Name(b"XObject".to_vec())),
                (b"Subtype".to_vec(), Object::Name(b"Form".to_vec())),
            ]),
            form_content.encode().unwrap(),
        ));
        let literal_annot_id = doc.add_object(Object::Dictionary(lopdf::Dictionary::from_iter([
            (b"Type".to_vec(), Object::Name(b"Annot".to_vec())),
            (b"Subtype".to_vec(), Object::Name(b"Text".to_vec())),
            (b"Contents".to_vec(), Object::string_literal("ANNOTSECRET")),
        ])));
        let utf16: Vec<u8> = [
            0xfe, 0xff, 0, b'A', 0, b'N', 0, b'N', 0, b'O', 0, b'T', 0, b'S', 0, b'E', 0, b'C', 0,
            b'R', 0, b'E', 0, b'T',
        ]
        .to_vec();
        let hex_annot_id = doc.add_object(Object::Dictionary(lopdf::Dictionary::from_iter([
            (b"Type".to_vec(), Object::Name(b"Annot".to_vec())),
            (b"Subtype".to_vec(), Object::Name(b"Text".to_vec())),
            (
                b"Contents".to_vec(),
                Object::String(utf16, lopdf::StringFormat::Hexadecimal),
            ),
        ])));
        let page = doc.get_object_mut(page_id).unwrap().as_dict_mut().unwrap();
        page.set(
            "Resources",
            lopdf::Dictionary::from_iter([(
                b"XObject".to_vec(),
                lopdf::Dictionary::from_iter([(
                    "Fm1".as_bytes().to_vec(),
                    Object::Reference(form_id),
                )])
                .into(),
            )]),
        );
        page.set(
            "Annots",
            Object::Array(vec![
                Object::Reference(literal_annot_id),
                Object::Reference(hex_annot_id),
            ]),
        );
        let mut input = Vec::new();
        doc.save_to(&mut input).unwrap();

        let clean = redact_terms_in_pdf(&input, &["FORMSECRET", "ANNOTSECRET"]).unwrap();
        let reloaded = Document::load_mem(&clean).unwrap();
        let form = reloaded.get_object(form_id).unwrap().as_stream().unwrap();
        assert!(!String::from_utf8_lossy(&form.content).contains("FORMSECRET"));
        for annot_id in [literal_annot_id, hex_annot_id] {
            let annot = reloaded.get_object(annot_id).unwrap().as_dict().unwrap();
            let contents = annot.get(b"Contents").unwrap().as_str().unwrap();
            assert!(
                !contents
                    .windows(b"ANNOTSECRET".len())
                    .any(|w| w == b"ANNOTSECRET")
            );
            assert!(!contents.windows(2).any(|w| w == [0, b'A']));
        }
        for object in reloaded.objects.values() {
            assert_no_dangling_references(&reloaded, object);
        }
    }

    #[test]
    fn nested_form_and_invisible_ocr_text_are_removed_after_round_trip() {
        let bytes = create_test_pdf("title", &[("page", "placeholder")]).unwrap();
        let mut doc = Document::load_mem(&bytes).unwrap();
        let page_id = *doc.get_pages().values().next().unwrap();

        let nested_content = Content {
            operations: vec![
                lopdf::content::Operation::new("BT", vec![]),
                lopdf::content::Operation::new("Tj", vec![Object::string_literal("NESTEDSECRET")]),
                lopdf::content::Operation::new("ET", vec![]),
            ],
        };
        let nested_id = doc.add_object(lopdf::Stream::new(
            lopdf::Dictionary::from_iter([
                (b"Type".to_vec(), Object::Name(b"XObject".to_vec())),
                (b"Subtype".to_vec(), Object::Name(b"Form".to_vec())),
            ]),
            nested_content.encode().unwrap(),
        ));
        let outer_id = doc.add_object(lopdf::Stream::new(
            lopdf::Dictionary::from_iter([
                (b"Type".to_vec(), Object::Name(b"XObject".to_vec())),
                (b"Subtype".to_vec(), Object::Name(b"Form".to_vec())),
                (
                    b"Resources".to_vec(),
                    lopdf::Dictionary::from_iter([(
                        b"XObject".to_vec(),
                        lopdf::Dictionary::from_iter([(
                            b"Nested".to_vec(),
                            Object::Reference(nested_id),
                        )])
                        .into(),
                    )])
                    .into(),
                ),
            ]),
            Content {
                operations: vec![lopdf::content::Operation::new(
                    "Do",
                    vec![Object::Name(b"Nested".to_vec())],
                )],
            }
            .encode()
            .unwrap(),
        ));
        let page_content = Content {
            operations: vec![
                lopdf::content::Operation::new("BT", vec![]),
                lopdf::content::Operation::new("Tr", vec![3.into()]),
                lopdf::content::Operation::new("Tj", vec![Object::string_literal("OCRSECRET")]),
                lopdf::content::Operation::new("ET", vec![]),
            ],
        };
        let page_stream_id = doc.add_object(lopdf::Stream::new(
            lopdf::Dictionary::new(),
            page_content.encode().unwrap(),
        ));
        let page = doc.get_object_mut(page_id).unwrap().as_dict_mut().unwrap();
        page.set("Contents", Object::Reference(page_stream_id));
        page.set(
            "Resources",
            lopdf::Dictionary::from_iter([(
                b"XObject".to_vec(),
                lopdf::Dictionary::from_iter([(b"Outer".to_vec(), Object::Reference(outer_id))])
                    .into(),
            )]),
        );
        let mut input = Vec::new();
        doc.save_to(&mut input).unwrap();

        let clean = redact_terms_in_pdf(&input, &["NESTEDSECRET", "OCRSECRET"]).unwrap();
        verify_text_removed(&clean, "NESTEDSECRET").unwrap();
        verify_text_removed(&clean, "OCRSECRET").unwrap();
        let reloaded = Document::load_mem(&clean).unwrap();
        let nested_stream = reloaded.get_object(nested_id).unwrap().as_stream().unwrap();
        let page_bytes = reloaded.get_page_content(page_id);
        for raw in [&nested_stream.content, &page_bytes] {
            let content = Content::decode(raw).unwrap();
            assert!(content.operations.iter().all(|op| {
                !op.operands.iter().any(|operand| match operand {
                    Object::String(bytes, _) => bytes.windows(6).any(|w| w == b"SECRET"),
                    _ => false,
                })
            }));
        }
        for object in reloaded.objects.values() {
            assert_no_dangling_references(&reloaded, object);
        }
    }

    fn assert_no_dangling_references(doc: &Document, object: &Object) {
        match object {
            Object::Reference(id) => assert!(doc.objects.contains_key(id), "dangling ref {id:?}"),
            Object::Array(items) => items
                .iter()
                .for_each(|item| assert_no_dangling_references(doc, item)),
            Object::Dictionary(dict) => dict
                .iter()
                .for_each(|(_, value)| assert_no_dangling_references(doc, value)),
            Object::Stream(stream) => stream
                .dict
                .iter()
                .for_each(|(_, value)| assert_no_dangling_references(doc, value)),
            _ => {}
        }
    }

    #[test]
    fn redacting_one_word_preserves_unrelated_page_text_without_page_overlay() {
        let bytes = create_test_pdf("title", &[("Secret", "Unrelated visible text")]).unwrap();
        let redacted = redact_text_in_pdf(&bytes, "Secret").unwrap();
        verify_text_removed(&redacted, "Secret").unwrap();
        let doc = Document::load_mem(&redacted).unwrap();
        let text = doc.extract_text(&[1]).unwrap_or_default();
        assert!(text.contains("Unrelated visible text"), "{text}");
        let content = doc.get_page_content(*doc.get_pages().get(&1).unwrap());
        assert!(!String::from_utf8_lossy(&content).contains("612 792 re"));
    }

    #[test]
    fn sanitizer_round_trips_and_removes_active_catalog_actions() {
        let bytes = create_test_pdf("title", &[("page", "body")]).unwrap();
        let mut doc = Document::load_mem(&bytes).unwrap();
        let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        doc.get_object_mut(root)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("OpenAction", Object::Dictionary(lopdf::Dictionary::new()));
        let mut input = Vec::new();
        doc.save_to(&mut input).unwrap();
        let clean = sanitize_document(&input).unwrap();
        let reloaded = Document::load_mem(&clean).unwrap();
        assert!(
            !reloaded
                .get_object(root)
                .unwrap()
                .as_dict()
                .unwrap()
                .has(b"OpenAction")
        );
        assert!(!reloaded.trailer.has(b"Info"));
    }

    #[test]
    fn multiple_terms_redact_and_round_trip() {
        let bytes = create_test_pdf("title", &[("Alpha", "Beta")]).unwrap();
        let clean = redact_terms_in_pdf(&bytes, &["Alpha", "Beta"]).unwrap();
        let doc = Document::load_mem(&clean).unwrap();
        let text = doc.extract_text(&[1]).unwrap_or_default();
        assert!(!text.contains("Alpha") && !text.contains("Beta"));
    }

    #[test]
    fn redacts_term_split_across_tj_strings() {
        let bytes = create_test_pdf("title", &[("page", "placeholder")]).unwrap();
        let mut doc = Document::load_mem(&bytes).unwrap();
        let page_id = *doc.get_pages().values().next().unwrap();
        let content = Content {
            operations: vec![
                lopdf::content::Operation::new("BT", vec![]),
                lopdf::content::Operation::new(
                    "TJ",
                    vec![Object::Array(vec![
                        Object::string_literal("TOP"),
                        (-40).into(),
                        Object::string_literal("SECRET"),
                    ])],
                ),
                lopdf::content::Operation::new("ET", vec![]),
            ],
        };
        let stream = doc.add_object(lopdf::Stream::new(
            lopdf::Dictionary::new(),
            content.encode().unwrap(),
        ));
        doc.get_object_mut(page_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Contents", Object::Reference(stream));
        let mut input = Vec::new();
        doc.save_to(&mut input).unwrap();
        let clean = redact_text_in_pdf(&input, "OPSE").unwrap();
        verify_text_removed(&clean, "OPSE").unwrap();
    }

    #[test]
    fn reports_image_and_type0_font_redaction_risks() {
        let bytes = create_test_pdf("title", &[("page", "body")]).unwrap();
        let mut doc = Document::load_mem(&bytes).unwrap();
        let page_id = *doc.get_pages().values().next().unwrap();
        let image = doc.add_object(lopdf::Stream::new(
            lopdf::Dictionary::from_iter([(b"Subtype".to_vec(), Object::Name(b"Image".to_vec()))]),
            vec![],
        ));
        let font = doc.add_object(lopdf::Dictionary::from_iter([(
            b"Subtype".to_vec(),
            Object::Name(b"Type0".to_vec()),
        )]));
        let page = doc.get_object_mut(page_id).unwrap().as_dict_mut().unwrap();
        page.set(
            "Resources",
            lopdf::Dictionary::from_iter([
                (
                    b"XObject".to_vec(),
                    lopdf::Dictionary::from_iter([(b"Im1".to_vec(), Object::Reference(image))])
                        .into(),
                ),
                (
                    b"Font".to_vec(),
                    lopdf::Dictionary::from_iter([(b"F0".to_vec(), Object::Reference(font))])
                        .into(),
                ),
            ]),
        );
        let report = inspect_redaction_risks(&doc);
        assert_eq!(report.pages_with_images, vec![1]);
        assert_eq!(report.pages_with_composite_fonts, vec![1]);
    }

    #[test]
    fn redacts_octal_and_escaped_literal_strings() {
        let bytes = create_test_pdf("title", &[("page", "placeholder")]).unwrap();
        let mut doc = Document::load_mem(&bytes).unwrap();
        let page_id = *doc.get_pages().values().next().unwrap();
        // lopdf serializes literal parentheses and backslashes with escapes; octal is decoded too.
        let content = Content {
            operations: vec![
                lopdf::content::Operation::new("BT", vec![]),
                lopdf::content::Operation::new("Tj", vec![Object::string_literal("A(B)\\C")]),
                lopdf::content::Operation::new(
                    "Tj",
                    vec![Object::String(
                        b"OCTAL".to_vec(),
                        lopdf::StringFormat::Literal,
                    )],
                ),
                lopdf::content::Operation::new("ET", vec![]),
            ],
        };
        let stream = doc.add_object(lopdf::Stream::new(
            lopdf::Dictionary::new(),
            content.encode().unwrap(),
        ));
        doc.get_object_mut(page_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Contents", Object::Reference(stream));
        let mut input = Vec::new();
        doc.save_to(&mut input).unwrap();
        let clean = redact_terms_in_pdf(&input, &["(B)", "OCTAL"]).unwrap();
        verify_text_removed(&clean, "OCTAL").unwrap();
    }

    #[test]
    fn redacts_and_verifies_winansi_bytes() {
        let bytes = create_test_pdf("title", &[("page", "placeholder")]).unwrap();
        let mut doc = Document::load_mem(&bytes).unwrap();
        let page_id = *doc.get_pages().values().next().unwrap();
        let content = Content {
            operations: vec![
                lopdf::content::Operation::new("BT", vec![]),
                lopdf::content::Operation::new(
                    "Tj",
                    vec![Object::String(
                        vec![0x93, b'P', b'R', b'I', b'C', b'E'],
                        lopdf::StringFormat::Literal,
                    )],
                ),
                lopdf::content::Operation::new("ET", vec![]),
            ],
        };
        let stream = doc.add_object(lopdf::Stream::new(
            lopdf::Dictionary::new(),
            content.encode().unwrap(),
        ));
        doc.get_object_mut(page_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Contents", Object::Reference(stream));
        let mut input = Vec::new();
        doc.save_to(&mut input).unwrap();
        let clean = redact_text_in_pdf(&input, "“PRICE").unwrap();
        assert!(verify_text_removed(&clean, "“PRICE").is_ok());
        assert!(
            verify_encoded_text_removed(&input, &[0x93, b'P', b'R', b'I', b'C', b'E'], "“PRICE")
                .is_err()
        );
    }

    #[test]
    fn redacts_hex_string_from_content_and_round_trips() {
        let bytes = create_test_pdf("title", &[("page", "placeholder")]).unwrap();
        let mut doc = Document::load_mem(&bytes).unwrap();
        let page_id = *doc.get_pages().values().next().unwrap();
        let content = Content {
            operations: vec![
                lopdf::content::Operation::new("BT", vec![]),
                lopdf::content::Operation::new(
                    "Tj",
                    vec![Object::String(
                        b"TOPSECRET".to_vec(),
                        lopdf::StringFormat::Hexadecimal,
                    )],
                ),
                lopdf::content::Operation::new(
                    "Tj",
                    vec![Object::String(
                        encode_utf16be("TOPSECRET").unwrap(),
                        lopdf::StringFormat::Hexadecimal,
                    )],
                ),
                lopdf::content::Operation::new("ET", vec![]),
            ],
        };
        let stream = doc.add_object(lopdf::Stream::new(
            lopdf::Dictionary::new(),
            content.encode().unwrap(),
        ));
        doc.get_object_mut(page_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Contents", Object::Reference(stream));
        let mut input = Vec::new();
        doc.save_to(&mut input).unwrap();

        let clean = redact_text_in_pdf(&input, "SECRET").unwrap();
        verify_text_removed(&clean, "SECRET").unwrap();
        let loaded = Document::load_mem(&clean).unwrap();
        let content = loaded.get_page_content(page_id);
        assert!(!String::from_utf8_lossy(&content).contains("SECRET"));
        let decoded = Content::decode(&content).unwrap();
        assert!(
            decoded
                .operations
                .iter()
                .all(|op| { !format!("{:?}", op.operands).contains("SECRET") })
        );
    }

    #[test]
    fn metadata_cleanup_removes_info_and_xmp_without_dangling_catalog_reference() {
        let bytes = create_test_pdf("title", &[("page", "body")]).unwrap();
        let mut doc = Document::load_mem(&bytes).unwrap();
        let xmp = doc.add_object(lopdf::Stream::new(
            lopdf::Dictionary::from_iter([(b"Type".to_vec(), Object::Name(b"Metadata".to_vec()))]),
            b"<x:xmpmeta/>".to_vec(),
        ));
        let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        doc.get_object_mut(root)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Metadata", Object::Reference(xmp));
        let info = doc.trailer.get(b"Info").unwrap().as_reference().unwrap();
        scrub_metadata(&mut doc);
        assert!(!doc.trailer.has(b"Info"));
        assert!(
            !doc.get_object(root)
                .unwrap()
                .as_dict()
                .unwrap()
                .has(b"Metadata")
        );
        assert!(doc.get_object(info).is_err());
        assert!(doc.get_object(xmp).is_err());
    }
}
