use crate::object::{Dict, stream::{FilterResult, ImageDecodeParams}};

pub(crate) fn decode(data: &[u8], _: &Dict<'_>, params: &ImageDecodeParams) -> Option<FilterResult<'static>> {
    super::jpx::decode(data, params)
}
