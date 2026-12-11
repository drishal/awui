//! Newline-delimited awui-mesh/1 JSON-RPC. A reader bounds bytes, skips bounded shell noise,
//! then validates JSON-RPC 2.0 calls/notifications/responses. No local I/O here.
use std::collections::VecDeque;
use serde_json::Value;

pub const PREAMBLE: &[u8] = b"AWUI-MESH/1 READY\n";
pub const MAX_LINE_BYTES: usize = 1024 * 1024;
pub const MAX_NOISE_BYTES: usize = 64 * 1024;
#[derive(Debug, Clone, PartialEq)]
pub enum ParseState { NeedMore, InvalidRequest(&'static str), InvalidParams(&'static str) }
#[derive(Debug, Clone, PartialEq)]
pub struct Request { pub jsonrpc: String, pub method: String, pub params: Option<Value>, pub id: Option<Value> }
#[derive(Debug, Clone, PartialEq)]
pub struct Response { pub jsonrpc: String, pub id: Value, pub result: Option<Value>, pub error: Option<Value> }
#[derive(Clone)]
pub struct LineReader { buffered: Vec<u8>, searched: usize, discarded: usize, await_preamble: bool }
impl Default for LineReader { fn default() -> Self { Self::new(false) } }
impl LineReader {
    pub fn new(await_preamble: bool) -> Self { Self { buffered: vec![], searched: 0, discarded: 0, await_preamble } }
    pub fn saw_preamble(&self) -> bool { !self.await_preamble }
    /// Push arbitrary split chunks. A protocol cap is not a read bound; the caller must close on error.
    /// Feed arbitrary split chunks. Invalid JSON is a protocol violation, not a string to deliver.
    pub fn push(&mut self, chunk: &[u8], mut lines: impl FnMut(String) -> Result<Option<Value>, ParseState>) -> Result<Option<Value>, ParseState> {
        self.buffered.extend_from_slice(chunk);
        loop {
            let Some(nl) = self.buffered[self.searched..].iter().position(|byte| *byte == b'\n').map(|index| index + self.searched) else {
                self.searched = self.buffered.len().saturating_sub(1); self.check_bounds()?; return Ok(None)
            };
            let line = self.buffered[..nl].to_vec();
            self.buffered.drain(..nl + 1);
            self.searched = 0;
            let mut line = line;
            if line.last() == Some(&b'\r') { line.truncate(line.len() - 1); }
            if self.await_preamble {
                if line.as_slice() == &PREAMBLE[..PREAMBLE.len() - 1] { self.await_preamble = false; continue }
                self.discarded += line.len() + 1; self.check_bounds()?; continue
            }
            let text = String::from_utf8_lossy(&line).into_owned();
            let value: Value = serde_json::from_str(&text).map_err(|_| ParseState::InvalidRequest("malformed JSON"))?;
            validate_jsonrpc(&value)?;
            let response = lines(text)?.or(Some(value));
            return Ok(response)
        }
        }
    fn check_bounds(&self) -> Result<(), ParseState> {
        let pending_preamble = self.await_preamble && self.buffered.len() <= PREAMBLE.len() && PREAMBLE.starts_with(&self.buffered);
        if self.await_preamble && self.discarded + if pending_preamble {0}else{self.buffered.len()} > MAX_NOISE_BYTES { return Err(ParseState::InvalidRequest("more than 64 KiB of shell noise before the preamble")) }
        if !self.await_preamble && self.buffered.len() > MAX_LINE_BYTES { return Err(ParseState::InvalidRequest("a mesh line longer than 1 MiB")) }
        Ok(())
    }
    pub fn take_buffered(&mut self) -> Vec<u8> { std::mem::take(&mut self.buffered) }
}
fn validate_jsonrpc(value: &Value) -> Result<(), ParseState> {
    let Some(map) = value.as_object() else { return Err(ParseState::InvalidRequest("a line is not a JSON object")) };
    if map.get("jsonrpc").and_then(Value::as_str) != Some("2.0") { return Err(ParseState::InvalidRequest("no jsonrpc '2.0' marker")) }
    if map.get("method").and_then(Value::as_str).is_some() {
        if map.get("params").is_some_and(|value| !value.is_object() && !value.is_array()) { return Err(ParseState::InvalidParams("params is not an object or array")) }
        if map.get("id").is_some_and(|value| !value.is_number() && !value.is_string()) { return Err(ParseState::InvalidRequest("request id is not a number or string")) }
        return Ok(())
    }
    if let Some(id) = map.get("id") {
        if !id.is_number() && !id.is_string() { return Err(ParseState::InvalidRequest("response id is not a number or string")) }
        if map.contains_key("result") == map.contains_key("error") { return Err(ParseState::InvalidRequest("a response has neither or both result and error")) }
        if let Some(error) = map.get("error") {
            if !error.is_object() || error.get("code").is_none_or(|code| !code.is_number()) || error.get("message").is_none_or(|message| !message.is_string()) { return Err(ParseState::InvalidParams("error lacks numeric code and a string message")) }
        }
        return Ok(())
    }
    Err(ParseState::InvalidRequest("not a request, notification or response"))
}
#[derive(Clone, Default)]
pub struct PeerQueue { bytes: VecDeque<String>, queued_bytes: usize, server: bool }
impl PeerQueue {
    pub fn new(server: bool) -> Self { Self { bytes: VecDeque::new(),queued_bytes:0,server } }
    pub fn start(&mut self) { if self.server {self.enqueue_raw(String::from_utf8_lossy(PREAMBLE).into_owned());} }
    fn enqueue_raw(&mut self, text: String) { self.queued_bytes += text.len();self.bytes.push_back(text); }
    pub fn encode(&mut self, value: &Value) -> Result<bool,String> {
        if self.queued_bytes > 16 * 1024 * 1024 { return Err("more than 16 MiB waiting to be written".into()) }
        let line = serde_json::to_string(value).map_err(|error|error.to_string())?;
        if line.len() + 1 > MAX_LINE_BYTES {
            if value.get("id").is_some() && (value.get("result").is_some() || value.get("error").is_some()) {
                self.enqueue_raw(serde_json::json!({"jsonrpc":"2.0","id":value.get("id"),"error":{"code":-33004,"message":"the answer is larger than 1048576 bytes","data":{"code":"limit"}}}).to_string() + "\n"); return Ok(true)
            }
            return Err("outgoing line is over 1 MiB".into())
        }
        self.enqueue_raw(line + "\n");Ok(false)
    }
    pub fn drain(&mut self) -> Option<String> {
        let result = self.bytes.pop_front()?;self.queued_bytes = self.queued_bytes.saturating_sub(result.len());Some(result)
    }
    pub fn queued_bytes(&self) -> usize { self.queued_bytes }
}
#[cfg(test)] mod tests {
    use super::*;
    use serde_json::json;
    #[test] fn noise_and_split_preambles_are_bounded() {
        let mut r = LineReader::new(true);
        assert!(r.push(b"shell\r\nnot json\r\n", |_| Ok(None)).unwrap() == None);
        let seen = r.push(b"AWUI-MESH/1 READY\r\n{\"jsonrpc\":\"2.0\",\"method\":\"ping\",\"id\":4}\n", |line| Ok(Option::<Value>::None)).unwrap();
        assert!(seen.is_some());
        let mut split = LineReader::new(true);
        let mut done = None;let mut received = 0;
        for byte in PREAMBLE {done = split.push(&[*byte],|_|{received+=1;Ok(None)}).unwrap();}
        assert!(done.is_none());assert!(split.saw_preamble());
        let frame = serde_json::to_string(&json!({"jsonrpc":"2.0","method":"ping","id":4})).unwrap() + "\n";
        let answer = split.push(frame.as_bytes(), |line| { received += 1; Ok(Some(serde_json::from_str(&line).expect("JSON"))) }).unwrap();
        assert_eq!(received,1);
    }
    #[test] fn malformed_frames_and_huge_noise_are_fatal() {
        let mut r = LineReader::new(false); assert!(r.push(b"not json\n", |_| Ok(None)).is_err());
        let mut r = LineReader::new(true);
        let result = r.push(&vec![b'x';MAX_NOISE_BYTES + 1], |_| Ok(None));
        assert!(result.is_err());
    }
    #[test] fn result_and_request_shape_preserved_with_queue_bounds() {
        let mut reader = LineReader::new(false);assert!(reader.push(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":null}\n", |text| Ok(serde_json::from_str(&text).map(Some).unwrap())).unwrap().is_some());
        let new_value = json!({"jsonrpc":"2.0","method":"fs.read","id":"abc"});
        let mut queue = PeerQueue::new(true);queue.start();queue.encode(&new_value).unwrap();
        assert_eq!(queue.drain().unwrap(),"AWUI-MESH/1 READY\n");assert_eq!(queue.drain().unwrap(),serde_json::to_string(&new_value).unwrap() + "\n");
        let mut queue = PeerQueue::new(false);assert!(queue.encode(&json!({"jsonrpc":"2.0","method":"x","large":"x".repeat(MAX_LINE_BYTES)})).is_err());
    }
}
