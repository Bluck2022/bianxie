use crate::timeutil::{parse_rfc3339_to_local, LocalDate};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceInfo {
    #[allow(dead_code)]
    pub name: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentDto {
    pub name: String,
    #[serde(default)]
    pub filename: String,
    #[serde(rename = "type", default)]
    pub mime_type: String,
    #[serde(default)]
    pub external_link: String,
}

impl AttachmentDto {
    pub fn is_image(&self) -> bool {
        if self.mime_type.to_ascii_lowercase().starts_with("image/") {
            return true;
        }
        let lower = self.filename.to_ascii_lowercase();
        lower.ends_with(".png")
            || lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".webp")
            || lower.ends_with(".gif")
            || lower.ends_with(".bmp")
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MemoDto {
    pub name: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub space: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub attachments: Vec<AttachmentDto>,
    #[serde(default)]
    pub create_time: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListMemosResponse {
    #[serde(default)]
    pub memos: Vec<MemoDto>,
    #[serde(default)]
    pub next_page_token: String,
}

#[derive(Debug, Clone)]
pub struct MemoItem {
    pub name: String,
    pub content: String,
    pub attachments: Vec<AttachmentDto>,
    pub local_date: LocalDate,
    pub local_time_hhmm: String,
    pub timestamp_secs: i64,
}

impl MemoItem {
    fn from_dto(dto: MemoDto) -> Self {
        let (local_date, local_time_hhmm, timestamp_secs) = parse_rfc3339_to_local(&dto.create_time);
        Self {
            name: dto.name,
            content: dto.content.trim_end().to_string(),
            attachments: dto.attachments,
            local_date,
            local_time_hhmm,
            timestamp_secs,
        }
    }
}

#[derive(Clone)]
pub struct MemosClient {
    base_url: String,
    token: String,
    space_name: String,
}

impl MemosClient {
    pub fn new(base_url: String, token: String, space_name: String) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            token,
            space_name,
        }
    }

    fn request(
        &self,
        method: &str,
        url: &str,
        json_body: Option<&[u8]>,
    ) -> Result<(u32, Vec<u8>), String> {
        winhttp_request(method, url, Some(&self.token), json_body)
    }

    fn request_json<T: for<'de> Deserialize<'de>>(
        &self,
        method: &str,
        url: &str,
        payload: Option<&serde_json::Value>,
    ) -> Result<T, String> {
        let body_bytes = match payload {
            Some(v) => Some(serde_json::to_vec(v).map_err(|e| format!("JSON 序列化失败: {}", e))?),
            None => None,
        };
        let (status, resp_bytes) = self.request(method, url, body_bytes.as_deref())?;
        if !(200..300).contains(&status) {
            let text = String::from_utf8_lossy(&resp_bytes);
            let short: String = text.chars().take(160).collect();
            return Err(format!("HTTP {} {}", status, short));
        }
        serde_json::from_slice(&resp_bytes).map_err(|e| format!("解析 JSON 响应失败: {}", e))
    }

    pub fn fetch_space_info(&self) -> Result<SpaceInfo, String> {
        let url = format!("{}/api/{}", self.base_url, self.space_name);
        self.request_json("GET", &url, None)
    }

    pub fn list_recent_space_memos(&self) -> Result<Vec<MemoItem>, String> {
        let filter = format!("space == \"{}\"", self.space_name);
        let mut results = Vec::new();
        let mut page_token = String::new();

        for _ in 0..2 {
            let mut url = format!(
                "{}/api/memos?pageSize=50&filter={}",
                self.base_url,
                percent_encode(&filter)
            );
            if !page_token.is_empty() {
                url.push_str(&format!("&pageToken={}", percent_encode(&page_token)));
            }

            let body: ListMemosResponse = self.request_json("GET", &url, None)?;
            for m in body.memos {
                if !m.state.is_empty() && m.state != "NORMAL" {
                    continue;
                }
                if !m.space.is_empty() && m.space != self.space_name {
                    continue;
                }
                results.push(MemoItem::from_dto(m));
            }

            if body.next_page_token.is_empty() {
                break;
            }
            page_token = body.next_page_token;
        }

        results.sort_by(|a, b| b.timestamp_secs.cmp(&a.timestamp_secs));
        Ok(results)
    }

    pub fn upload_attachment(
        &self,
        filename: &str,
        mime_type: &str,
        bytes: &[u8],
    ) -> Result<AttachmentDto, String> {
        let url = format!("{}/api/attachments", self.base_url);
        let payload = serde_json::json!({
            "filename": filename,
            "type": mime_type,
            "content": BASE64.encode(bytes),
        });
        self.request_json("POST", &url, Some(&payload))
    }

    pub fn create_memo(
        &self,
        content: &str,
        attachments: &[AttachmentDto],
    ) -> Result<MemoItem, String> {
        let url = format!("{}/api/memos", self.base_url);
        let payload = serde_json::json!({
            "content": content,
            "visibility": "SPACE",
            "space": self.space_name,
        });
        let mut created: MemoDto = self.request_json("POST", &url, Some(&payload))?;

        if !attachments.is_empty() {
            self.set_memo_attachments(&created.name, attachments)?;
            created.attachments = attachments.to_vec();
        }

        Ok(MemoItem::from_dto(created))
    }

    pub fn set_memo_attachments(
        &self,
        memo_name: &str,
        attachments: &[AttachmentDto],
    ) -> Result<(), String> {
        let url = format!("{}/api/{}/attachments", self.base_url, memo_name);
        let att_refs: Vec<serde_json::Value> = attachments
            .iter()
            .map(|a| serde_json::json!({ "name": a.name }))
            .collect();
        let payload = serde_json::json!({
            "name": memo_name,
            "attachments": att_refs,
        });
        let body = serde_json::to_vec(&payload).map_err(|e| format!("JSON 序列化失败: {}", e))?;
        let (status, resp) = self.request("PATCH", &url, Some(&body))?;
        if !(200..300).contains(&status) {
            let text = String::from_utf8_lossy(&resp);
            return Err(format!("HTTP {} {}", status, text));
        }
        Ok(())
    }

    pub fn delete_attachment_from_memo(
        &self,
        memo_name: &str,
        remaining_attachments: &[AttachmentDto],
        deleted_attachment_name: &str,
    ) -> Result<(), String> {
        self.set_memo_attachments(memo_name, remaining_attachments)?;

        let url = format!("{}/api/{}", self.base_url, deleted_attachment_name);
        let (status, resp) = self.request("DELETE", &url, None)?;
        if (200..300).contains(&status) || status == 404 {
            Ok(())
        } else {
            let text = String::from_utf8_lossy(&resp);
            Err(format!("HTTP {} {}", status, text))
        }
    }

    pub fn delete_memo(&self, memo_name: &str) -> Result<(), String> {
        let url = format!("{}/api/{}", self.base_url, memo_name);
        let (status, resp) = self.request("DELETE", &url, None)?;
        if (200..300).contains(&status) || status == 404 {
            Ok(())
        } else {
            let text = String::from_utf8_lossy(&resp);
            Err(format!("HTTP {} {}", status, text))
        }
    }

    pub fn update_memo(
        &self,
        memo_name: &str,
        content: &str,
        all_attachments: Option<&[AttachmentDto]>,
    ) -> Result<MemoItem, String> {
        let url = format!("{}/api/{}?updateMask=content", self.base_url, memo_name);
        let payload = serde_json::json!({
            "name": memo_name,
            "content": content,
        });
        let mut updated: MemoDto = self.request_json("PATCH", &url, Some(&payload))?;
        if let Some(atts) = all_attachments {
            self.set_memo_attachments(memo_name, atts)?;
            updated.attachments = atts.to_vec();
        }
        Ok(MemoItem::from_dto(updated))
    }

    pub fn fetch_attachment_bytes(
        &self,
        att: &AttachmentDto,
        thumbnail: bool,
    ) -> Result<Vec<u8>, String> {
        let url = if !att.external_link.is_empty() {
            att.external_link.clone()
        } else {
            let fname = if att.filename.is_empty() {
                "image.png"
            } else {
                att.filename.as_str()
            };
            let encoded_name = percent_encode(fname);
            if thumbnail {
                format!(
                    "{}/file/{}/{}?thumbnail=true",
                    self.base_url, att.name, encoded_name
                )
            } else {
                format!("{}/file/{}/{}", self.base_url, att.name, encoded_name)
            }
        };

        let (status, bytes) = self.request("GET", &url, None)?;
        if !(200..300).contains(&status) {
            return Err(format!("下载图片失败: HTTP {}", status));
        }
        Ok(bytes)
    }
}

struct ParsedUrl {
    https: bool,
    host: String,
    port: u16,
    path_and_query: String,
}

fn parse_url(url: &str) -> Result<ParsedUrl, String> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("无效 URL（需以 http:// 或 https:// 开头）: {}", url));
    };

    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].to_string()),
        None => (rest, "/".to_string()),
    };

    let (host, port) = if let Some(colon) = authority.rfind(':') {
        if let Ok(p) = authority[colon + 1..].parse::<u16>() {
            (authority[..colon].to_string(), p)
        } else {
            (authority.to_string(), if https { 443 } else { 80 })
        }
    } else {
        (authority.to_string(), if https { 443 } else { 80 })
    };

    Ok(ParsedUrl {
        https,
        host,
        port,
        path_and_query,
    })
}

fn winhttp_request(
    method: &str,
    url: &str,
    bearer_token: Option<&str>,
    json_body: Option<&[u8]>,
) -> Result<(u32, Vec<u8>), String> {
    let parsed = parse_url(url)?;
    let host_w = to_wide(&parsed.host);
    let path_w = to_wide(&parsed.path_and_query);
    let method_w = to_wide(method);

    let mut headers = String::new();
    if let Some(tok) = bearer_token {
        headers.push_str(&format!("Authorization: Bearer {}\r\n", tok));
    }
    if json_body.is_some() {
        headers.push_str("Content-Type: application/json\r\n");
    }
    let headers_w: Vec<u16> = headers.encode_utf16().collect();

    unsafe {
        let session = WinHttpOpen(
            w!("BianxieMemos/0.1"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen 失败".to_string());
        }

        let _ = WinHttpSetTimeouts(session, 10_000, 10_000, 30_000, 30_000);

        let connect = WinHttpConnect(session, PCWSTR(host_w.as_ptr()), parsed.port, 0);
        if connect.is_null() {
            let _ = WinHttpCloseHandle(session);
            return Err(format!("连接服务器失败: {}", parsed.host));
        }

        let flags = if parsed.https { WINHTTP_FLAG_SECURE } else { Default::default() };
        let req = WinHttpOpenRequest(
            connect,
            PCWSTR(method_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null_mut(),
            flags,
        );
        if req.is_null() {
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
            return Err("WinHttpOpenRequest 失败".to_string());
        }

        let res = (|| -> Result<(u32, Vec<u8>), String> {
            let (body_ptr, body_len) = match json_body {
                Some(b) if !b.is_empty() => (Some(b.as_ptr() as *const std::ffi::c_void), b.len() as u32),
                _ => (None, 0),
            };
            let hdr_slice = if headers_w.is_empty() {
                None
            } else {
                Some(headers_w.as_slice())
            };

            WinHttpSendRequest(req, hdr_slice, body_ptr, body_len, body_len, 0)
                .map_err(|e| format!("发送网络请求失败: {}", e))?;

            WinHttpReceiveResponse(req, std::ptr::null_mut())
                .map_err(|e| format!("接收响应失败: {}", e))?;

            let mut status_code: u32 = 0;
            let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
            WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status_code as *mut u32 as *mut _),
                &mut status_len,
                std::ptr::null_mut(),
            )
            .map_err(|e| format!("读取 HTTP 状态码失败: {}", e))?;

            let mut out = Vec::new();
            loop {
                let mut avail: u32 = 0;
                WinHttpQueryDataAvailable(req, &mut avail)
                    .map_err(|e| format!("查询响应数据失败: {}", e))?;
                if avail == 0 {
                    break;
                }
                let to_read = avail.min(64 * 1024) as usize;
                let mut chunk = vec![0u8; to_read];
                let mut read: u32 = 0;
                WinHttpReadData(req, chunk.as_mut_ptr() as *mut _, to_read as u32, &mut read)
                    .map_err(|e| format!("读取响应体失败: {}", e))?;
                if read == 0 {
                    break;
                }
                out.extend_from_slice(&chunk[..read as usize]);
                if out.len() > 25 * 1024 * 1024 {
                    break;
                }
            }

            Ok((status_code, out))
        })();

        let _ = WinHttpCloseHandle(req);
        let _ = WinHttpCloseHandle(connect);
        let _ = WinHttpCloseHandle(session);
        res
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_url_and_encode() {
        let p = parse_url("https://memos.example.com/api/memos?a=1").unwrap();
        assert!(p.https);
        assert_eq!(p.host, "memos.example.com");
        assert_eq!(p.port, 443);
        assert_eq!(p.path_and_query, "/api/memos?a=1");

        let p2 = parse_url("http://127.0.0.1:5230/api/auth/me").unwrap();
        assert!(!p2.https);
        assert_eq!(p2.host, "127.0.0.1");
        assert_eq!(p2.port, 5230);

        assert_eq!(percent_encode("space == \"a/b\""), "space%20%3D%3D%20%22a%2Fb%22");
    }

    #[test]
    #[ignore]
    fn live_e2e_memos_space_and_image_lifecycle() {
        let (cfg, _, _) = crate::config::AppConfig::load_or_default();
        assert!(cfg.is_configured(), "config.toml must be configured for live E2E test");
        let client = MemosClient::new(
            cfg.normalized_base_url(),
            cfg.api_token.clone(),
            cfg.space_resource_name(),
        );

        // 1. Space check
        let space = client.fetch_space_info().expect("fetch_space_info");
        assert!(!space.title.is_empty());

        // 2. Upload 1x1 valid PNG
        let tiny_png: [u8; 67] = [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        let att = client
            .upload_attachment("bianxie_e2e_test.png", "image/png", &tiny_png)
            .expect("upload_attachment");
        assert!(att.name.starts_with("attachments/"));

        // 3. Create memo in space with attachment
        let memo = client
            .create_memo("[bianxie E2E 联调测试，即将自动清理]", &[att.clone()])
            .expect("create_memo");
        assert!(memo.name.starts_with("memos/"));

        // 4. Verify thumbnail download & listing
        let thumb_bytes = client
            .fetch_attachment_bytes(&att, true)
            .expect("fetch_attachment_bytes");
        assert!(!thumb_bytes.is_empty());

        let listed = client
            .list_recent_space_memos()
            .expect("list_recent_space_memos");
        assert!(listed.iter().any(|m| m.name == memo.name));

        // 4.5 Update memo content and verify sync
        let updated = client
            .update_memo(&memo.name, "[bianxie E2E 联调测试 - 已编辑修改]", None)
            .expect("update_memo");
        assert_eq!(updated.content, "[bianxie E2E 联调测试 - 已编辑修改]");

        // 5. Delete attachment from memo (unbind + delete)
        client
            .delete_attachment_from_memo(&memo.name, &[], &att.name)
            .expect("delete_attachment_from_memo");

        // 6. Clean up test memo so user's space stays completely clean
        client.delete_memo(&memo.name).expect("delete_memo");
    }
}
