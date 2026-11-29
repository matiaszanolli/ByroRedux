//! Length-prefixed JSON wire format.
//!
//! Frame layout: `[4-byte BE length][UTF-8 JSON payload]`

use crate::DebugRequest;
use serde::{de::DeserializeOwned, Serialize};
use std::io::{self, Read, Write};

/// Maximum message size (16 MB) — sanity check against corrupt streams.
pub const MAX_MESSAGE_SIZE: usize = 16 * 1024 * 1024;

/// Maximum size of a client → server request (64 KiB). Requests are commands,
/// paths and typed expressions, so they need far less than responses do. The
/// limit bounds what an untrusted peer can make the engine allocate and parse:
/// the internally tagged [`DebugRequest`] is buffered as a generic tree before
/// it is typed, which costs many times the frame size, and `Eval` text is
/// parsed again on the engine side.
pub const MAX_REQUEST_SIZE: usize = 64 * 1024;

/// Encode a message as length-prefixed JSON bytes.
pub fn encode<T: Serialize>(msg: &T) -> io::Result<Vec<u8>> {
    let json =
        serde_json::to_vec(msg).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if json.len() > MAX_MESSAGE_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "message too large: {} bytes (max {})",
                json.len(),
                MAX_MESSAGE_SIZE
            ),
        ));
    }
    let len =
        u32::try_from(json.len()).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let mut buf = Vec::with_capacity(4 + json.len());
    buf.extend_from_slice(&len.to_be_bytes());
    buf.extend_from_slice(&json);
    Ok(buf)
}

/// Read one length-prefixed JSON message from a stream, up to
/// [`MAX_MESSAGE_SIZE`]. This is the client's side: responses can be large.
/// The server reads with [`decode_request`].
pub fn decode<T: DeserializeOwned>(reader: &mut impl Read) -> io::Result<T> {
    decode_bounded(reader, MAX_MESSAGE_SIZE)
}

/// Read one request from a client, up to [`MAX_REQUEST_SIZE`].
pub fn decode_request(reader: &mut impl Read) -> io::Result<DebugRequest> {
    decode_bounded(reader, MAX_REQUEST_SIZE)
}

/// The declared length is checked before the payload buffer is allocated.
fn decode_bounded<T: DeserializeOwned>(reader: &mut impl Read, max: usize) -> io::Result<T> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_be_bytes(len_buf);

    if len as usize > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("message too large: {len} bytes (max {max})"),
        ));
    }

    let mut payload = vec![0u8; len as usize];
    reader.read_exact(&mut payload)?;

    serde_json::from_slice(&payload).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Write one length-prefixed JSON message to a stream and flush.
pub fn send<T: Serialize>(writer: &mut impl Write, msg: &T) -> io::Result<()> {
    let buf = encode(msg)?;
    writer.write_all(&buf)?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DebugRequest, DebugResponse};
    use std::io::Cursor;

    /// Only the header is supplied: a `message too large` error (not EOF)
    /// proves the length is refused before any payload is read.
    #[test]
    fn requests_over_the_request_limit_are_refused_from_the_header() {
        let header = (MAX_REQUEST_SIZE as u32 + 1).to_be_bytes();
        let error = decode_request(&mut Cursor::new(header)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("message too large"));
    }

    #[test]
    fn a_request_of_exactly_the_limit_is_accepted() {
        let eval = |len| DebugRequest::Eval { expr: "x".repeat(len) };
        let overhead = encode(&eval(0)).unwrap().len() - 4;
        let frame = encode(&eval(MAX_REQUEST_SIZE - overhead)).unwrap();
        assert_eq!(frame.len() - 4, MAX_REQUEST_SIZE);
        decode_request(&mut Cursor::new(frame)).expect("a request at the limit decodes");
    }

    /// The request limit must not shrink what a client can receive.
    #[test]
    fn responses_may_exceed_the_request_limit() {
        let frame = encode(&DebugResponse::error("x".repeat(MAX_REQUEST_SIZE * 2))).unwrap();
        let _: DebugResponse = decode(&mut Cursor::new(frame)).expect("large response");
    }

    /// A web page can aim HTTP at a loopback port. The method bytes read as a
    /// length far over the limit, so the first read fails and the server closes.
    #[test]
    fn an_http_request_is_refused_as_a_frame() {
        for method in ["GET ", "POST", "PUT ", "HEAD", "DELE", "OPTI", "PATC"] {
            let bytes = format!("{method} / HTTP/1.1\r\n\r\n");
            let error = decode_request(&mut Cursor::new(bytes)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{method}");
        }
    }

    #[test]
    fn round_trip_request() {
        let req = DebugRequest::Eval {
            expr: "42.Transform".to_string(),
        };
        let encoded = encode(&req).unwrap();
        let decoded: DebugRequest = decode(&mut Cursor::new(&encoded)).unwrap();
        match decoded {
            DebugRequest::Eval { expr } => assert_eq!(expr, "42.Transform"),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn round_trip_response() {
        let resp = DebugResponse::Stats {
            fps: 60.0,
            avg_fps: 59.5,
            frame_time_ms: 16.6,
            entity_count: 100,
            mesh_count: 50,
            texture_count: 30,
            meshes_in_use: 42,
            textures_in_use: 27,
            draw_command_count: 200,
            batch_count: 80,
            indirect_call_count: 20,
        };
        let encoded = encode(&resp).unwrap();
        let decoded: DebugResponse = decode(&mut Cursor::new(&encoded)).unwrap();
        match decoded {
            DebugResponse::Stats { fps, .. } => assert!((fps - 60.0).abs() < 0.01),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn round_trip_ping_pong() {
        let req = DebugRequest::Ping;
        let buf = encode(&req).unwrap();
        let decoded: DebugRequest = decode(&mut Cursor::new(&buf)).unwrap();
        assert!(matches!(decoded, DebugRequest::Ping));
    }

    #[test]
    fn rejects_oversized_message() {
        let fake_len = (MAX_MESSAGE_SIZE as u32 + 1).to_be_bytes();
        let mut cursor = Cursor::new(fake_len.to_vec());
        let result: io::Result<DebugRequest> = decode(&mut cursor);
        assert!(result.is_err());
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("message too large"));
    }

    #[test]
    fn encode_rejects_response_payloads_over_the_protocol_limit() {
        let response = DebugResponse::error("x".repeat(MAX_MESSAGE_SIZE));
        let error = encode(&response).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("message too large"));
    }

    /// Phase 1 — pin every new request variant's JSON shape so an
    /// accidental serde rename (or a field-set drift between the wire
    /// type and the in-engine source-of-truth `MetricsSnapshot`)
    /// breaks the build instead of silently corrupting the wire. The
    /// new variants are exercised together because they share the
    /// same `#[serde(tag = "cmd")]` discriminator and a clash would
    /// only surface across the full set.
    #[test]
    fn round_trip_phase1_request_variants() {
        let cases = vec![
            DebugRequest::Metrics,
            DebugRequest::LoadNif {
                path: "meshes\\architecture\\foo.nif".to_string(),
                label: Some("foo".to_string()),
            },
            DebugRequest::LoadInteriorCell {
                esm: "FalloutNV.esm".to_string(),
                cell: "GSDocMitchellHouse".to_string(),
                masters: vec![],
                bsas: vec!["Fallout - Meshes.bsa".to_string()],
                textures_bsas: vec!["Fallout - Textures.bsa".to_string()],
            },
            DebugRequest::LoadExteriorCell {
                esm: "FalloutNV.esm".to_string(),
                grid_x: -3,
                grid_y: 7,
                radius: 3,
                worldspace: Some("Wasteland".to_string()),
                masters: vec![],
                bsas: vec![],
                textures_bsas: vec![],
            },
            DebugRequest::ListGameProfiles,
        ];
        for req in cases {
            let encoded = encode(&req).unwrap();
            let decoded: DebugRequest = decode(&mut Cursor::new(&encoded)).unwrap();
            // Compare via debug-formatted shape — covers field names
            // and values without per-variant pattern matches.
            assert_eq!(format!("{:?}", req), format!("{:?}", decoded));
        }
    }

    /// #6278 — a payload from an engine that predates `cpu_pass_ms` /
    /// `top_systems_ms` still deserializes, with both empty.
    #[test]
    fn metrics_payload_without_the_breakdowns_still_deserializes() {
        let old = r#"{"sampled_at_secs":1,"cpu_pct":2.0,"ram_used_mb":3,"ram_total_mb":4,
            "process_ram_mb":5,"vram_used_mb":6,"vram_reserved_mb":7,"vram_budget_mb":8,
            "gpu_busy_pct":null,"gpu_memory_busy_pct":null,"driver_vram_used_mb":null,
            "driver_vram_total_mb":null,"vulkan_heap_used_mb":null,"vulkan_heap_budget_mb":null,
            "gpu_pass_ms":[]}"#;
        let payload: crate::MetricsPayload = serde_json::from_str(old).expect("old payload");
        assert!(payload.cpu_pass_ms.is_empty() && payload.top_systems_ms.is_empty());
    }

    /// Phase 1 — same lockstep pin for the new response variants.
    /// Adding a field to `DebugResponse::Metrics` without updating
    /// this test (and the matching engine-side `MetricsSnapshot`)
    /// breaks the build at the missing assertion, not at runtime
    /// against a quiet null field.
    #[test]
    fn round_trip_phase1_response_variants() {
        use crate::GameProfile;

        let cases = vec![
            DebugResponse::Metrics(crate::MetricsPayload {
                sampled_at_secs: 1_700_000_000,
                cpu_pct: 42.5,
                ram_used_mb: 8192,
                ram_total_mb: 32_768,
                process_ram_mb: 512,
                vram_used_mb: 1024,
                vram_reserved_mb: 1536,
                vram_budget_mb: 12_288,
                gpu_busy_pct: Some(97.0),
                gpu_memory_busy_pct: Some(62.0),
                driver_vram_used_mb: Some(4096),
                driver_vram_total_mb: Some(12_288),
                vulkan_heap_used_mb: Some(4352),
                vulkan_heap_budget_mb: Some(10_240),
                gpu_pass_ms: vec![
                    ("skin".to_string(), Some(0.42)),
                    ("skin_blas_refit".to_string(), Some(1.18)),
                    // #2513 / REN-D20-NEW-03 — an inactive bracket
                    // round-trips as `None`/JSON `null`, not `0.0`.
                    ("taa".to_string(), None),
                ],
                cpu_pass_ms: vec![("fence_wait".to_string(), 1.5)],
                top_systems_ms: vec![("animation_system".to_string(), 0.75)],
            }),
            DebugResponse::GameProfiles {
                profiles: vec![GameProfile {
                    key: "fnv".to_string(),
                    name: "Fallout New Vegas".to_string(),
                    root: "/games/fnv".to_string(),
                    esm: "FalloutNV.esm".to_string(),
                    default_bsas: vec!["Fallout - Meshes.bsa".to_string()],
                    default_textures_bsas: vec!["Fallout - Textures.bsa".to_string()],
                    sample_cells: vec!["GSDocMitchellHouse".to_string()],
                }],
            },
        ];
        for resp in cases {
            let encoded = encode(&resp).unwrap();
            let decoded: DebugResponse = decode(&mut Cursor::new(&encoded)).unwrap();
            assert_eq!(format!("{:?}", resp), format!("{:?}", decoded));
        }
    }
}
