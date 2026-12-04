//! Reads and writes metadata through the Windows Property System: the same
//! property handlers Explorer's Details pane and Properties dialog use. Files
//! written this way show up in Explorer's columns and search exactly as if
//! Explorer had written them.

#![cfg(windows)]

mod safe;
mod thumbnail;

pub use thumbnail::{thumbnail, Rgba};

use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};

use headercrab_core::{
    rating, Error, Field, MediaKind, Metadata, MetadataBackend, Result, WriteOptions,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{E_OUTOFMEMORY, PROPERTYKEY};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_Author, PKEY_Comment, PKEY_Keywords, PKEY_Rating, PKEY_Subject, PKEY_Title,
};
use windows::Win32::System::Com::StructuredStorage::{
    InitPropVariantFromStringVector, PropVariantClear, PropVariantToStringAlloc,
    PropVariantToStringVectorAlloc, PropVariantToUInt32, PROPVARIANT, PROPVARIANT_0,
    PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemAlloc, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Variant::{VARENUM, VT_EMPTY, VT_LPWSTR, VT_UI4};
use windows::Win32::UI::Shell::PropertiesSystem::{
    IPropertyStore, SHGetPropertyStoreFromParsingName, GETPROPERTYSTOREFLAGS, GPS_DEFAULT,
    GPS_READWRITE,
};

/// Keeps COM initialized on the current thread for as long as it lives.
/// Create one per thread that uses it.
pub struct WindowsBackend {
    uninit_on_drop: bool,
}

impl WindowsBackend {
    pub fn new() -> Result<Self> {
        // S_OK and S_FALSE (already initialized) both need a matching
        // CoUninitialize. RPC_E_CHANGED_MODE means someone else initialized
        // COM differently; it still works for us, but isn't ours to undo.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Ok(WindowsBackend {
            uninit_on_drop: hr.is_ok(),
        })
    }
}

impl Drop for WindowsBackend {
    fn drop(&mut self) {
        if self.uninit_on_drop {
            unsafe { CoUninitialize() };
        }
    }
}

fn key(field: Field) -> &'static PROPERTYKEY {
    match field {
        Field::Title => &PKEY_Title,
        Field::Subject => &PKEY_Subject,
        Field::Rating => &PKEY_Rating,
        Field::Tags => &PKEY_Keywords,
        Field::Comment => &PKEY_Comment,
        Field::Authors => &PKEY_Author,
    }
}

fn backend_err(path: &Path, what: &str, err: windows::core::Error) -> Error {
    Error::Backend(format!("{}: {what}: {}", path.display(), err.message()))
}

/// Checks the file type and returns an absolute path, which the shell needs.
fn checked_path(path: &Path) -> Result<PathBuf> {
    if MediaKind::from_path(path).is_none() {
        return Err(Error::Unsupported(path.to_path_buf()));
    }
    if !path.is_file() {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{}: file not found", path.display()),
        )));
    }
    Ok(std::path::absolute(path)?)
}

fn open_store(path: &Path, flags: GETPROPERTYSTOREFLAGS) -> Result<IPropertyStore> {
    let hpath = HSTRING::from(path.as_os_str());
    unsafe { SHGetPropertyStoreFromParsingName(&hpath, None, flags) }
        .map_err(|e| backend_err(path, "couldn't open the file's properties", e))
}

impl MetadataBackend for WindowsBackend {
    fn read(&self, path: &Path) -> Result<Metadata> {
        let path = checked_path(path)?;
        let store = open_store(&path, GPS_DEFAULT)?;
        let get = |field: Field| {
            unsafe { store.GetValue(key(field)) }
                .map(PropVar)
                .map_err(|e| backend_err(&path, &format!("couldn't read {field}"), e))
        };

        Ok(Metadata {
            title: to_string(&get(Field::Title)?),
            subject: to_string(&get(Field::Subject)?),
            rating: to_u32(&get(Field::Rating)?).map_or(0, rating::windows_to_stars),
            tags: to_strings(&get(Field::Tags)?),
            comment: to_string(&get(Field::Comment)?),
            authors: to_strings(&get(Field::Authors)?),
        })
    }

    fn write(
        &self,
        path: &Path,
        metadata: &Metadata,
        fields: &[Field],
        options: &WriteOptions,
    ) -> Result<()> {
        if fields.is_empty() {
            return Ok(());
        }
        let path = checked_path(path)?;
        if std::fs::metadata(&path)?.permissions().readonly() {
            return Err(Error::ReadOnly(path));
        }
        let modified = if options.keep_modified_date {
            Some(safe::modified_time(&path)?)
        } else {
            None
        };

        // Write to a copy and check it; the original isn't touched until
        // the copy is known to be good.
        let temp = safe::TempCopy::of(&path)?;
        write_in_place(temp.path(), &path, metadata, fields)?;

        let written = self.read(temp.path()).map_err(|_| Error::VerifyFailed {
            path: path.clone(),
            field: fields[0],
        })?;
        if let Some(&field) = metadata
            .changed_fields(&written)
            .iter()
            .find(|f| fields.contains(f))
        {
            return Err(Error::VerifyFailed { path, field });
        }

        temp.replace(&path)?;
        if let Some(time) = modified {
            safe::set_modified_time(&path, time)?;
        }
        Ok(())
    }
}

/// Sets `fields` on `file` through its property handler and commits.
/// Errors name `shown_as` (the user's file) rather than the temporary copy.
fn write_in_place(
    file: &Path,
    shown_as: &Path,
    metadata: &Metadata,
    fields: &[Field],
) -> Result<()> {
    let path = shown_as.to_path_buf();
    let hfile = HSTRING::from(file.as_os_str());
    let store: IPropertyStore =
        unsafe { SHGetPropertyStoreFromParsingName(&hfile, None, GPS_READWRITE) }
            .map_err(|e| backend_err(&path, "couldn't open the file's properties", e))?;

    for &field in fields {
        let value = match field {
            Field::Title => text_value(metadata.title.as_deref()),
            Field::Subject => text_value(metadata.subject.as_deref()),
            Field::Comment => text_value(metadata.comment.as_deref()),
            Field::Tags => list_value(&metadata.tags),
            Field::Authors => list_value(&metadata.authors),
            Field::Rating => Ok(match rating::stars_to_windows(metadata.rating)? {
                Some(stored) => PropVar::from_u32(stored),
                None => PropVar::empty(),
            }),
        }
        .map_err(|e| backend_err(&path, &format!("couldn't prepare {field}"), e))?;

        // An empty value removes the property from the file.
        unsafe { store.SetValue(key(field), &value.0) }.map_err(|e| {
            if is_not_writable(&e) {
                Error::FieldNotWritable {
                    path: path.clone(),
                    field,
                }
            } else {
                backend_err(&path, &format!("couldn't set {field}"), e)
            }
        })?;
    }

    // Nothing touches the file until Commit, so a failure above leaves
    // it as it was.
    unsafe { store.Commit() }.map_err(|e| backend_err(&path, "couldn't save", e))
}

/// Errors handlers return for properties a file type doesn't support.
fn is_not_writable(err: &windows::core::Error) -> bool {
    const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
    const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
    matches!(err.code().0, E_INVALIDARG | E_NOTIMPL)
}

/// Owns a PROPVARIANT and frees whatever it points to when dropped.
struct PropVar(PROPVARIANT);

impl Drop for PropVar {
    fn drop(&mut self) {
        unsafe {
            let _ = PropVariantClear(&mut self.0);
        }
    }
}

impl PropVar {
    fn empty() -> Self {
        PropVar(PROPVARIANT::default())
    }

    fn is_empty(&self) -> bool {
        unsafe { self.0.Anonymous.Anonymous.vt == VT_EMPTY }
    }

    fn new(vt: VARENUM, data: PROPVARIANT_0_0_0) -> Self {
        PropVar(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt,
                    Anonymous: data,
                    ..Default::default()
                }),
            },
        })
    }

    fn from_u32(value: u32) -> Self {
        PropVar::new(VT_UI4, PROPVARIANT_0_0_0 { ulVal: value })
    }

    /// A VT_LPWSTR string, allocated with CoTaskMemAlloc as PropVariantClear expects.
    fn from_str(text: &str) -> windows::core::Result<Self> {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = std::mem::size_of_val(wide.as_slice());
        let ptr = unsafe { CoTaskMemAlloc(bytes) } as *mut u16;
        if ptr.is_null() {
            return Err(E_OUTOFMEMORY.into());
        }
        unsafe { std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len()) };
        Ok(PropVar::new(
            VT_LPWSTR,
            PROPVARIANT_0_0_0 {
                pwszVal: PWSTR(ptr),
            },
        ))
    }
}

fn text_value(text: Option<&str>) -> windows::core::Result<PropVar> {
    match text {
        Some(text) => PropVar::from_str(text),
        None => Ok(PropVar::empty()),
    }
}

/// A VT_VECTOR | VT_LPWSTR list, as Explorer stores Tags and Authors.
fn list_value(items: &[String]) -> windows::core::Result<PropVar> {
    if items.is_empty() {
        return Ok(PropVar::empty());
    }
    let wide: Vec<HSTRING> = items.iter().map(HSTRING::from).collect();
    let ptrs: Vec<PCWSTR> = wide.iter().map(|s| PCWSTR(s.as_ptr())).collect();
    unsafe { InitPropVariantFromStringVector(Some(&ptrs)) }.map(PropVar)
}

fn to_string(value: &PropVar) -> Option<String> {
    if value.is_empty() {
        return None;
    }
    let pwstr = unsafe { PropVariantToStringAlloc(&value.0) }.ok()?;
    let text = unsafe { pwstr.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(pwstr.0 as *const _)) };
    text.filter(|t| !t.trim().is_empty())
}

fn to_strings(value: &PropVar) -> Vec<String> {
    if value.is_empty() {
        return Vec::new();
    }
    let mut array: *mut PWSTR = std::ptr::null_mut();
    let mut count = 0u32;
    if unsafe { PropVariantToStringVectorAlloc(&value.0, &mut array, &mut count) }.is_err() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let item = unsafe { *array.add(i) };
        if let Ok(text) = unsafe { item.to_string() } {
            out.push(text);
        }
        unsafe { CoTaskMemFree(Some(item.0 as *const _)) };
    }
    unsafe { CoTaskMemFree(Some(array as *const _)) };
    out
}

fn to_u32(value: &PropVar) -> Option<u32> {
    if value.is_empty() {
        return None;
    }
    unsafe { PropVariantToUInt32(&value.0) }.ok()
}
