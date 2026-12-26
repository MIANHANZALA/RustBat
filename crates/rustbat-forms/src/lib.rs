//! AcroForm field reading, updating, and JSON export/import.

use lopdf::{Document, Object, ObjectId, dictionary};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum FormError {
    #[error("Form field '{0}' not found")]
    FieldNotFound(String),
    #[error("PDF form error: {0}")]
    Pdf(String),
}

pub type Result<T> = std::result::Result<T, FormError>;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum FormFieldKind {
    Text,
    Checkbox,
    Radio,
    Dropdown,
}

/// Add a named AcroForm field and widget annotation to a page.
pub fn add_form_field(
    doc: &mut Document,
    page_index: usize,
    name: &str,
    kind: FormFieldKind,
    rect: [f32; 4],
    default_value: &str,
) -> Result<()> {
    if name.trim().is_empty()
        || rect.iter().any(|v| !v.is_finite())
        || rect[2] <= rect[0]
        || rect[3] <= rect[1]
    {
        return Err(FormError::Pdf("invalid field name or rectangle".into()));
    }
    validate_value(kind, default_value)?;
    let page_id = *doc
        .get_pages()
        .values()
        .nth(page_index)
        .ok_or_else(|| FormError::Pdf(format!("page {page_index} not found")))?;
    let (ft, value) = match kind {
        FormFieldKind::Text => ("Tx", Object::string_literal(default_value)),
        FormFieldKind::Dropdown => ("Ch", Object::string_literal(default_value)),
        FormFieldKind::Checkbox | FormFieldKind::Radio => (
            "Btn",
            if default_value.is_empty() || default_value == "Off" {
                Object::Name(b"Off".to_vec())
            } else {
                Object::Name(default_value.as_bytes().to_vec())
            },
        ),
    };
    let widget_id = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Widget", "Rect" => rect.iter().map(|v| Object::Real(f64::from(*v))).collect::<Vec<_>>() });
    let field_id = doc.add_object(dictionary! { "FT" => ft, "T" => Object::string_literal(name), "V" => value, "Kids" => vec![Object::Reference(widget_id)], "Ff" => if kind == FormFieldKind::Radio { 1 << 15 } else { 0 } });
    doc.get_object_mut(widget_id)
        .and_then(Object::as_dict_mut)
        .map_err(|e| FormError::Pdf(e.to_string()))?
        .set("Parent", Object::Reference(field_id));
    let acro_id = match doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"AcroForm").ok())
        .and_then(|o| o.as_reference().ok())
    {
        Some(id) => id,
        None => {
            let id = doc.add_object(dictionary! { "Fields" => Vec::<Object>::new() });
            doc.catalog_mut()
                .map_err(|e| FormError::Pdf(e.to_string()))?
                .set("AcroForm", Object::Reference(id));
            id
        }
    };
    let acro = doc
        .get_object_mut(acro_id)
        .and_then(Object::as_dict_mut)
        .map_err(|e| FormError::Pdf(e.to_string()))?;
    let fields = acro
        .get_mut(b"Fields")
        .and_then(Object::as_array_mut)
        .map_err(|e| FormError::Pdf(e.to_string()))?;
    fields.push(Object::Reference(field_id));
    let page = doc
        .get_object_mut(page_id)
        .and_then(Object::as_dict_mut)
        .map_err(|e| FormError::Pdf(e.to_string()))?;
    if !page.has(b"Annots") {
        page.set("Annots", Object::Array(Vec::new()));
    }
    let annots = page
        .get_mut(b"Annots")
        .and_then(Object::as_array_mut)
        .map_err(|e| FormError::Pdf(e.to_string()))?;
    annots.push(Object::Reference(widget_id));
    Ok(())
}

fn validate_value(kind: FormFieldKind, value: &str) -> Result<()> {
    let valid_chars = if kind == FormFieldKind::Text {
        value
            .bytes()
            .all(|b| b.is_ascii_graphic() || b == b' ' || b == b'\n' || b == b'\r')
    } else {
        value.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
    };
    if !valid_chars {
        return Err(FormError::Pdf("field value must be printable ASCII".into()));
    }
    if matches!(kind, FormFieldKind::Checkbox)
        && !(value.is_empty() || value == "Off" || value == "Yes")
    {
        return Err(FormError::Pdf("button value must be Off or Yes".into()));
    }
    Ok(())
}

/// Set a field value by its fully qualified name.
pub fn set_form_field_value(doc: &mut Document, name: &str, value: &str) -> Result<()> {
    let field = list_fields(doc)
        .into_iter()
        .find(|f| f.name == name)
        .ok_or_else(|| FormError::FieldNotFound(name.into()))?;
    let mut kind = match field.field_type.as_str() {
        "Tx" => FormFieldKind::Text,
        "Btn" => FormFieldKind::Checkbox,
        "Ch" => FormFieldKind::Dropdown,
        _ => return Err(FormError::Pdf("unsupported field type".into())),
    };
    let acro = doc
        .catalog()
        .map_err(|e| FormError::Pdf(e.to_string()))?
        .get(b"AcroForm")
        .map_err(|e| FormError::Pdf(e.to_string()))?
        .as_reference()
        .map_err(|e| FormError::Pdf(e.to_string()))?;
    let roots = doc
        .get_object(acro)
        .and_then(Object::as_dict)
        .and_then(|d| d.get(b"Fields"))
        .and_then(Object::as_array)
        .map_err(|e| FormError::Pdf(e.to_string()))?
        .clone();
    let id = roots
        .iter()
        .find_map(|o| {
            let id = o.as_reference().ok()?;
            let d = doc.get_dictionary(id).ok()?;
            let n = d.get(b"T").ok()?.as_str().ok()?;
            (n == name.as_bytes()).then_some(id)
        })
        .ok_or_else(|| FormError::FieldNotFound(name.into()))?;
    if kind == FormFieldKind::Checkbox {
        let flags = doc
            .get_dictionary(id)
            .ok()
            .and_then(|d| d.get(b"Ff").ok())
            .and_then(|o| o.as_i64().ok())
            .unwrap_or(0);
        if flags & (1 << 15) != 0 {
            kind = FormFieldKind::Radio;
        }
    }
    validate_value(kind, value)?;
    let d = doc
        .get_object_mut(id)
        .and_then(Object::as_dict_mut)
        .map_err(|e| FormError::Pdf(e.to_string()))?;
    d.set(
        "V",
        if matches!(kind, FormFieldKind::Checkbox | FormFieldKind::Radio) {
            Object::Name(if value.is_empty() || value == "Off" {
                b"Off".to_vec()
            } else {
                value.as_bytes().to_vec()
            })
        } else {
            Object::string_literal(value)
        },
    );
    Ok(())
}

/// Reset writable form fields to their `/DV` default, or to an empty value when none exists.
pub fn reset_form_fields(doc: &mut Document) -> Result<()> {
    let ids = form_field_ids(doc)?;
    for id in ids {
        let field = doc
            .get_dictionary(id)
            .map_err(|e| FormError::Pdf(e.to_string()))?;
        let flags = field
            .get(b"Ff")
            .ok()
            .and_then(|o| o.as_i64().ok())
            .unwrap_or(0);
        if flags & 1 != 0 {
            continue;
        }
        let field_type = field
            .get(b"FT")
            .ok()
            .and_then(|o| o.as_name().ok())
            .unwrap_or(b"");
        let default = field.get(b"DV").ok().cloned();
        let value = default.unwrap_or_else(|| match field_type {
            b"Btn" => Object::Name(b"Off".to_vec()),
            _ => Object::string_literal(""),
        });
        doc.get_object_mut(id)
            .and_then(Object::as_dict_mut)
            .map_err(|e| FormError::Pdf(e.to_string()))?
            .set("V", value);
    }
    Ok(())
}

/// Return the fully qualified names of required fields that have no value.
pub fn validate_required_fields(doc: &Document) -> Vec<String> {
    let Ok(ids) = form_field_ids(doc) else {
        return Vec::new();
    };
    ids.into_iter()
        .filter_map(|id| {
            let field = doc.get_dictionary(id).ok()?;
            let flags = field
                .get(b"Ff")
                .ok()
                .and_then(|o| o.as_i64().ok())
                .unwrap_or(0);
            if flags & (1 << 1) == 0 {
                return None;
            }
            let empty = match field.get(b"V").ok() {
                None => true,
                Some(value) => match value {
                    Object::String(bytes, _) => bytes.is_empty(),
                    Object::Name(name) => name.is_empty() || name == b"Off",
                    _ => true,
                },
            };
            if !empty {
                return None;
            }
            field
                .get(b"T")
                .ok()?
                .as_str()
                .ok()
                .map(|name| String::from_utf8_lossy(name).into_owned())
        })
        .collect()
}

fn form_field_ids(doc: &Document) -> Result<Vec<ObjectId>> {
    let acro = doc
        .catalog()
        .map_err(|e| FormError::Pdf(e.to_string()))?
        .get(b"AcroForm")
        .map_err(|e| FormError::Pdf(e.to_string()))?;
    let (_, acro) = doc
        .dereference(acro)
        .map_err(|e| FormError::Pdf(e.to_string()))?;
    let fields = acro
        .as_dict()
        .and_then(|d| d.get(b"Fields"))
        .and_then(Object::as_array)
        .map_err(|e| FormError::Pdf(e.to_string()))?;
    Ok(fields
        .iter()
        .filter_map(|o| o.as_reference().ok())
        .collect())
}

/// Flatten form widgets by removing widget annotations and interactive form data.
pub fn flatten_form_fields(doc: &mut Document) -> Result<()> {
    let widget_ids: Vec<ObjectId> = doc
        .objects
        .iter()
        .filter_map(|(id, obj)| {
            obj.as_dict()
                .ok()
                .filter(|d| {
                    d.get(b"Subtype").ok().and_then(|v| v.as_name().ok())
                        == Some(b"Widget".as_slice())
                })
                .map(|_| *id)
        })
        .collect();
    // Render each widget's current value into page content before detaching it.
    let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    for page_id in &pages {
        let annots = doc
            .get_dictionary(*page_id)
            .ok()
            .and_then(|p| p.get(b"Annots").ok())
            .and_then(|a| doc.dereference(a).ok())
            .and_then(|(_, a)| a.as_array().ok())
            .cloned()
            .unwrap_or_default();
        let mut drawing = String::new();
        let mut used_font = false;
        for annotation in annots {
            let Some(widget_id) = annotation
                .as_reference()
                .ok()
                .filter(|id| widget_ids.contains(id))
            else {
                continue;
            };
            let Ok(widget) = doc.get_dictionary(widget_id) else {
                continue;
            };
            let rect = widget.get(b"Rect").ok().and_then(|o| o.as_array().ok());
            let Some(rect) = rect.filter(|r| r.len() == 4) else {
                continue;
            };
            let nums: Option<Vec<f64>> = rect
                .iter()
                .map(|v| match v {
                    Object::Integer(n) => Some(*n as f64),
                    Object::Real(n) => Some(*n),
                    _ => None,
                })
                .collect();
            let Some(v) = nums else { continue };
            let (x0, y0, y1) = (v[0], v[1], v[3]);
            let parent = widget
                .get(b"Parent")
                .ok()
                .and_then(|o| o.as_reference().ok())
                .and_then(|id| doc.get_dictionary(id).ok());
            let Some(field) = parent else { continue };
            let ft = field
                .get(b"FT")
                .ok()
                .and_then(|o| o.as_name().ok())
                .unwrap_or(b"Tx");
            let value = field
                .get(b"V")
                .ok()
                .map(|o| match o {
                    Object::String(b, _) => String::from_utf8_lossy(b).into_owned(),
                    Object::Name(b) => String::from_utf8_lossy(b).into_owned(),
                    _ => String::new(),
                })
                .unwrap_or_default();
            let shown = if ft == b"Btn" {
                if value.is_empty() || value == "Off" {
                    "[ ]".to_owned()
                } else {
                    "[X]".to_owned()
                }
            } else {
                value
            };
            if shown.is_empty() {
                continue;
            }
            let lines: Vec<String> = shown
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .split('\n')
                .map(|line| {
                    line.replace('\\', "\\\\")
                        .replace('(', "\\(")
                        .replace(')', "\\)")
                })
                .collect();
            let line_count = lines.len().max(1) as f64;
            let box_h = (y1 - y0).max(1.0);
            let size = 12.0f64.min((box_h / line_count) * 0.85).max(4.0);
            let leading = size * 1.15;
            let start_y = if lines.len() > 1 {
                (y1 - size - 1.0).max(y0 + 1.0)
            } else {
                y0 + ((box_h - size) / 2.0).max(1.0)
            };
            drawing.push_str(&format!(
                "BT /RBFormF1 {size:.2} Tf {leading:.2} TL 1 0 0 1 {:.2} {:.2} Tm",
                x0 + 2.0,
                start_y
            ));
            for (idx, line) in lines.iter().enumerate() {
                if idx == 0 {
                    drawing.push_str(&format!(" ({line}) Tj"));
                } else {
                    drawing.push_str(&format!(" T* ({line}) Tj"));
                }
            }
            drawing.push_str(" ET\n");
            used_font = true;
        }
        if used_font {
            let font_id = doc.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"});
            let mut resources = doc
                .get_dictionary(*page_id)
                .ok()
                .and_then(|p| p.get(b"Resources").ok())
                .and_then(|o| doc.dereference(o).ok())
                .and_then(|(_, o)| o.as_dict().ok())
                .cloned()
                .unwrap_or_default();
            let mut fonts = resources
                .get(b"Font")
                .ok()
                .and_then(|o| doc.dereference(o).ok())
                .and_then(|(_, o)| o.as_dict().ok())
                .cloned()
                .unwrap_or_default();
            fonts.set("RBFormF1", Object::Reference(font_id));
            resources.set("Font", fonts);
            doc.get_object_mut(*page_id)
                .and_then(Object::as_dict_mut)
                .map_err(|e| FormError::Pdf(e.to_string()))?
                .set("Resources", resources);
            let stream_id = doc.add_object(lopdf::Stream::new(
                lopdf::Dictionary::new(),
                drawing.into_bytes(),
            ));
            let page = doc
                .get_object_mut(*page_id)
                .and_then(Object::as_dict_mut)
                .map_err(|e| FormError::Pdf(e.to_string()))?;
            let contents = page.get(b"Contents").ok().cloned();
            page.set(
                "Contents",
                match contents {
                    None => Object::Reference(stream_id),
                    Some(Object::Array(mut a)) => {
                        a.push(Object::Reference(stream_id));
                        Object::Array(a)
                    }
                    Some(other) => Object::Array(vec![other, Object::Reference(stream_id)]),
                },
            );
        }
    }
    for page_id in &pages {
        if let Ok(page) = doc.get_object_mut(*page_id).and_then(Object::as_dict_mut)
            && let Ok(annots) = page.get_mut(b"Annots").and_then(Object::as_array_mut)
        {
            annots.retain(|o| {
                o.as_reference()
                    .map_or(true, |id| !widget_ids.contains(&id))
            });
        }
    }
    if let Ok(catalog) = doc.catalog_mut() {
        catalog.remove(b"AcroForm");
    }
    for id in widget_ids {
        doc.objects.remove(&id);
    }
    Ok(())
}

/// Basic AcroForm field descriptor.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FormField {
    pub name: String,
    pub field_type: String,
    pub value: String,
    pub read_only: bool,
}

/// Enumerate top-level AcroForm fields in a PDF document.
#[must_use]
pub fn list_fields(doc: &Document) -> Vec<FormField> {
    let Ok(catalog) = doc.catalog() else {
        return Vec::new();
    };
    let Ok(acro_ref) = catalog.get(b"AcroForm") else {
        return Vec::new();
    };
    let Ok((_, acro_obj)) = doc.dereference(acro_ref) else {
        return Vec::new();
    };
    let Ok(acro_dict) = acro_obj.as_dict() else {
        return Vec::new();
    };
    let Ok(fields_obj) = acro_dict.get(b"Fields") else {
        return Vec::new();
    };
    let Ok((_, resolved)) = doc.dereference(fields_obj) else {
        return Vec::new();
    };
    let Ok(fields_arr) = resolved.as_array() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in fields_arr {
        let Ok((_, field_obj)) = doc.dereference(item) else {
            continue;
        };
        let Ok(d) = field_obj.as_dict() else {
            continue;
        };
        let name = d
            .get(b"T")
            .ok()
            .and_then(|o| o.as_str().ok())
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default();
        let field_type = d
            .get(b"FT")
            .ok()
            .and_then(|o| o.as_name().ok())
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_else(|| "Unknown".into());
        let value = d
            .get(b"V")
            .ok()
            .map(|o| match o {
                Object::String(b, _) | Object::Name(b) => String::from_utf8_lossy(b).into_owned(),
                _ => String::new(),
            })
            .unwrap_or_default();
        let ff = d.get(b"Ff").ok().and_then(|o| o.as_i64().ok()).unwrap_or(0);
        out.push(FormField {
            name,
            field_type,
            value,
            read_only: (ff & 1) != 0,
        });
    }
    out
}

/// Export enumerated form fields as JSON.
pub fn export_fields_json(doc: &Document) -> Result<String> {
    serde_json::to_string_pretty(&list_fields(doc)).map_err(|e| FormError::Pdf(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;

    #[test]
    fn resets_writable_fields_and_reports_required_missing_values() {
        let mut doc = Document::with_version("1.5");
        let required = doc.add_object(dictionary! { "FT" => "Tx", "T" => Object::string_literal("Required"), "V" => Object::string_literal("filled"), "DV" => Object::string_literal("default"), "Ff" => 2 });
        let missing = doc.add_object(dictionary! { "FT" => "Tx", "T" => Object::string_literal("Missing"), "V" => Object::string_literal(""), "Ff" => 2 });
        let readonly = doc.add_object(dictionary! { "FT" => "Tx", "T" => Object::string_literal("Locked"), "V" => Object::string_literal("keep"), "Ff" => 1 });
        let acro = doc.add_object(
            dictionary! { "Fields" => vec![required.into(), missing.into(), readonly.into()] },
        );
        let root = doc.add_object(dictionary! { "Type" => "Catalog", "AcroForm" => acro });
        doc.trailer.set("Root", root);

        assert_eq!(validate_required_fields(&doc), vec!["Missing"]);
        reset_form_fields(&mut doc).unwrap();
        assert_eq!(
            doc.get_dictionary(required)
                .unwrap()
                .get(b"V")
                .unwrap()
                .as_str()
                .unwrap(),
            b"default"
        );
        assert_eq!(
            doc.get_dictionary(missing)
                .unwrap()
                .get(b"V")
                .unwrap()
                .as_str()
                .unwrap(),
            b""
        );
        assert_eq!(
            doc.get_dictionary(readonly)
                .unwrap()
                .get(b"V")
                .unwrap()
                .as_str()
                .unwrap(),
            b"keep"
        );
        assert_eq!(validate_required_fields(&doc), vec!["Missing"]);
    }

    #[test]
    fn appearance_reset_and_required_validation_survive_save_reload() {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let page_id = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()] });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => vec![Object::Reference(page_id)], "Count" => 1
            }),
        );
        let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", root);
        add_form_field(
            &mut doc,
            0,
            "RequiredName",
            FormFieldKind::Text,
            [20.0, 20.0, 180.0, 44.0],
            "Default",
        )
        .unwrap();
        let field_id = form_field_ids(&doc).unwrap()[0];
        let widget_id = doc
            .get_dictionary(field_id)
            .unwrap()
            .get(b"Kids")
            .unwrap()
            .as_array()
            .unwrap()[0]
            .as_reference()
            .unwrap();
        let appearance_id = doc.add_object(lopdf::Stream::new(
            dictionary! {},
            b"appearance bytes".to_vec(),
        ));
        doc.get_object_mut(widget_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set(
                "AP",
                dictionary! {
                    "N" => Object::Reference(appearance_id)
                },
            );
        doc.get_object_mut(field_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Ff", 2);
        doc.get_object_mut(field_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("DV", Object::string_literal("Default"));
        set_form_field_value(&mut doc, "RequiredName", "Changed").unwrap();
        assert!(validate_required_fields(&doc).is_empty());
        reset_form_fields(&mut doc).unwrap();
        assert!(validate_required_fields(&doc).is_empty());
        assert_eq!(list_fields(&doc)[0].value, "Default");

        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        let mut reopened = Document::load_mem(&bytes).unwrap();
        assert_eq!(list_fields(&reopened)[0].value, "Default");
        assert!(validate_required_fields(&reopened).is_empty());
        let loaded_field = form_field_ids(&reopened).unwrap()[0];
        let loaded_widget = reopened
            .get_dictionary(loaded_field)
            .unwrap()
            .get(b"Kids")
            .unwrap()
            .as_array()
            .unwrap()[0]
            .as_reference()
            .unwrap();
        let ap = reopened
            .get_dictionary(loaded_widget)
            .unwrap()
            .get(b"AP")
            .unwrap()
            .as_dict()
            .unwrap();
        assert_eq!(ap.get(b"N").unwrap().as_reference().unwrap(), appearance_id);

        set_form_field_value(&mut reopened, "RequiredName", "").unwrap();
        assert_eq!(validate_required_fields(&reopened), vec!["RequiredName"]);
        let mut missing_bytes = Vec::new();
        reopened.save_to(&mut missing_bytes).unwrap();
        let mut missing_reopened = Document::load_mem(&missing_bytes).unwrap();
        assert_eq!(
            validate_required_fields(&missing_reopened),
            vec!["RequiredName"]
        );
        reset_form_fields(&mut missing_reopened).unwrap();
        assert!(validate_required_fields(&missing_reopened).is_empty());
        assert_eq!(list_fields(&missing_reopened)[0].value, "Default");
    }

    #[test]
    fn reads_empty_or_present_acroform_fields() {
        let mut doc = Document::with_version("1.5");
        let field_id = doc.add_object(dictionary! {
            "FT" => "Tx",
            "T" => Object::string_literal("FullName"),
            "V" => Object::string_literal("Ada Lovelace"),
        });
        let acro_id = doc.add_object(dictionary! { "Fields" => vec![field_id.into()] });
        let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "AcroForm" => acro_id });
        doc.trailer.set("Root", catalog_id);

        let fields = list_fields(&doc);
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name, "FullName");
        assert_eq!(fields[0].value, "Ada Lovelace");
    }

    #[test]
    fn fields_round_trip_and_flatten() {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let page_id = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(),0.into(),612.into(),792.into()] });
        doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page_id)], "Count" => 1 }));
        let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", root);
        add_form_field(
            &mut doc,
            0,
            "Name",
            FormFieldKind::Text,
            [20.0, 20.0, 180.0, 44.0],
            "Ada",
        )
        .unwrap();
        set_form_field_value(&mut doc, "Name", "Grace").unwrap();
        let mut saved = Vec::new();
        doc.save_to(&mut saved).unwrap();
        let mut loaded = Document::load_mem(&saved).unwrap();
        assert_eq!(list_fields(&loaded)[0].value, "Grace");
        flatten_form_fields(&mut loaded).unwrap();
        assert!(list_fields(&loaded).is_empty());
        let mut flattened = Vec::new();
        loaded.save_to(&mut flattened).unwrap();
        let reopened = Document::load_mem(&flattened).unwrap();
        assert!(reopened.catalog().unwrap().get(b"AcroForm").is_err());
        assert!(reopened.extract_text(&[1]).unwrap().contains("Grace"));
    }

    #[test]
    fn all_field_kinds_and_multiline_survive_flatten_preserving_other_annots() {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let note_id = doc.add_object(dictionary! {
            "Type" => "Annot",
            "Subtype" => "Text",
            "Rect" => vec![10.into(), 10.into(), 30.into(), 30.into()],
            "Contents" => Object::string_literal("KeepMe"),
        });
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Annots" => vec![Object::Reference(note_id)],
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![Object::Reference(page_id)],
                "Count" => 1
            }),
        );
        let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", root);

        add_form_field(
            &mut doc,
            0,
            "Notes",
            FormFieldKind::Text,
            [20.0, 40.0, 260.0, 90.0],
            "Line One\nLine Two (ok)",
        )
        .unwrap();
        add_form_field(
            &mut doc,
            0,
            "Agree",
            FormFieldKind::Checkbox,
            [20.0, 100.0, 44.0, 124.0],
            "Off",
        )
        .unwrap();
        set_form_field_value(&mut doc, "Agree", "Yes").unwrap();
        add_form_field(
            &mut doc,
            0,
            "Choice",
            FormFieldKind::Radio,
            [20.0, 140.0, 44.0, 164.0],
            "OptionA",
        )
        .unwrap();
        add_form_field(
            &mut doc,
            0,
            "Country",
            FormFieldKind::Dropdown,
            [20.0, 180.0, 200.0, 204.0],
            "Pakistan",
        )
        .unwrap();
        set_form_field_value(&mut doc, "Country", "Canada").unwrap();

        assert_eq!(
            list_fields(&doc)
                .iter()
                .find(|f| f.name == "Country")
                .unwrap()
                .field_type,
            "Ch"
        );
        assert_eq!(
            list_fields(&doc)
                .iter()
                .find(|f| f.name == "Agree")
                .unwrap()
                .value,
            "Yes"
        );

        flatten_form_fields(&mut doc).unwrap();
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        let reopened = Document::load_mem(&out).unwrap();
        assert!(reopened.catalog().unwrap().get(b"AcroForm").is_err());

        let page_obj = *reopened.get_pages().values().next().unwrap();
        let annots = reopened
            .get_dictionary(page_obj)
            .unwrap()
            .get(b"Annots")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(annots.len(), 1, "unrelated Text annotation must survive");

        let text = reopened.extract_text(&[1]).unwrap();
        assert!(text.contains("Line One"), "missing line 1: {text}");
        assert!(text.contains("Line Two (ok)"), "missing line 2: {text}");
        assert!(text.contains("[X]"), "missing checked box: {text}");
        assert!(text.contains("Canada"), "missing dropdown value: {text}");
    }
}
