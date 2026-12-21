use super::Extracted;
use crate::model::Open;

pub fn identify(_file_name: &str, _content: &str, _open: &Open) -> bool {
    false
}

pub fn extract(_file_name: &str, _content: &str, _open: &Open, _opens: &[Open]) -> Result<Extracted, String> {
    Err("not implemented".into())
}
