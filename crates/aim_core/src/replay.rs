//! Clean-room export and binary replay formats:
//! KovaaK `Stats.csv` (13 columns), KovaaK `.perf` Proto3 binary wire encoder,
//! and native `.calibre_replay` (`CLBR`) lossless high-rate input/event replay.

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayError(pub String);

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ReplayError {}

// ---------------------------------------------------------------------------
// KovaaK Stats.csv (13 columns)
// ---------------------------------------------------------------------------

pub const STATS_CSV_HEADER: &str = "Kill,Timestamp,HitCount,MissCount,Accuracy,DamageDone,DamagePossible,TimeToKill,AvgDistance,TargetName,WeaponName,PlayerHealth,BotHealth";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatsCsvRow {
    pub kill: u64,
    pub timestamp_secs: f64,
    pub hit_count: u64,
    pub miss_count: u64,
    pub accuracy: f64,
    pub damage_done: f64,
    pub damage_possible: f64,
    pub time_to_kill_secs: f64,
    pub avg_distance: f64,
    pub target_name: String,
    pub weapon_name: String,
    pub player_health: f64,
    pub bot_health: f64,
}

fn sanitize_f64(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        let escaped = s.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        s.to_string()
    }
}

impl StatsCsvRow {
    pub fn to_csv_row(&self) -> String {
        format!(
            "{},{:.3},{},{},{:.4},{:.2},{:.2},{:.3},{:.3},{},{},{:.1},{:.1}",
            self.kill,
            sanitize_f64(self.timestamp_secs),
            self.hit_count,
            self.miss_count,
            sanitize_f64(self.accuracy),
            sanitize_f64(self.damage_done),
            sanitize_f64(self.damage_possible),
            sanitize_f64(self.time_to_kill_secs),
            sanitize_f64(self.avg_distance),
            csv_escape(&self.target_name),
            csv_escape(&self.weapon_name),
            sanitize_f64(self.player_health),
            sanitize_f64(self.bot_health),
        )
    }
}

pub fn export_stats_csv(rows: &[StatsCsvRow]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(STATS_CSV_HEADER.len() + 1 + rows.len() * 96);
    out.push_str(STATS_CSV_HEADER);
    out.push('\n');
    for row in rows {
        let _ = writeln!(out, "{}", row.to_csv_row());
    }
    out
}

// ---------------------------------------------------------------------------
// Clean-room Proto3 wire encoder for KovaaK `.perf`
// ---------------------------------------------------------------------------

pub const PERF_SCHEMA_VERSION: u32 = 1;

const WIRE_VARINT: u8 = 0;
const WIRE_LEN: u8 = 2;
const WIRE_FIXED32: u8 = 5;

pub mod proto_wire {
    use super::{WIRE_FIXED32, WIRE_LEN, WIRE_VARINT};

    #[inline]
    pub fn write_varint(out: &mut Vec<u8>, mut v: u64) {
        while v >= 0x80 {
            out.push(((v as u8) & 0x7F) | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    #[inline]
    pub fn write_tag(out: &mut Vec<u8>, field_number: u32, wire_type: u8) {
        write_varint(out, ((field_number as u64) << 3) | (wire_type as u64));
    }

    pub fn write_uint32(out: &mut Vec<u8>, field_number: u32, v: u32) {
        if v != 0 {
            write_tag(out, field_number, WIRE_VARINT);
            write_varint(out, v as u64);
        }
    }

    pub fn write_int32(out: &mut Vec<u8>, field_number: u32, v: i32) {
        if v != 0 {
            write_tag(out, field_number, WIRE_VARINT);
            write_varint(out, (v as i64) as u64);
        }
    }

    pub fn write_int64(out: &mut Vec<u8>, field_number: u32, v: i64) {
        if v != 0 {
            write_tag(out, field_number, WIRE_VARINT);
            write_varint(out, v as u64);
        }
    }

    pub fn write_float(out: &mut Vec<u8>, field_number: u32, v: f32) {
        if v.is_finite() && v != 0.0 {
            write_tag(out, field_number, WIRE_FIXED32);
            out.extend_from_slice(&v.to_le_bytes());
        }
    }

    pub fn write_string(out: &mut Vec<u8>, field_number: u32, s: &str) {
        if !s.is_empty() {
            write_tag(out, field_number, WIRE_LEN);
            write_varint(out, s.len() as u64);
            out.extend_from_slice(s.as_bytes());
        }
    }

    pub fn write_message(out: &mut Vec<u8>, field_number: u32, payload: &[u8]) {
        if !payload.is_empty() {
            write_repeated_message(out, field_number, payload);
        }
    }

    /// Always writes tag + length (including 0-byte empty payload) for repeated submessages.
    pub fn write_repeated_message(out: &mut Vec<u8>, field_number: u32, payload: &[u8]) {
        write_tag(out, field_number, WIRE_LEN);
        write_varint(out, payload.len() as u64);
        out.extend_from_slice(payload);
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChallengeProfileSnapshot {
    pub timelimit_secs: f32,
    pub dpi: u32,
    pub cm_per_360: f32,
    pub hfov_deg: f32,
    pub weapon_name: String,
}

impl ChallengeProfileSnapshot {
    pub fn encode_proto(&self, out: &mut Vec<u8>) {
        proto_wire::write_float(out, 1, self.timelimit_secs);
        proto_wire::write_uint32(out, 2, self.dpi);
        proto_wire::write_float(out, 3, self.cm_per_360);
        proto_wire::write_float(out, 4, self.hfov_deg);
        proto_wire::write_string(out, 5, &self.weapon_name);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerfHeader {
    pub scenario_name: String,
    pub scenario_hash: String,
    pub challenge_start_utc: i64,
    pub schema_version: u32,
    pub profile: ChallengeProfileSnapshot,
}

impl Default for PerfHeader {
    fn default() -> Self {
        Self {
            scenario_name: String::new(),
            scenario_hash: String::new(),
            challenge_start_utc: 0,
            schema_version: PERF_SCHEMA_VERSION,
            profile: ChallengeProfileSnapshot::default(),
        }
    }
}

impl PerfHeader {
    pub fn encode_proto(&self, out: &mut Vec<u8>) {
        proto_wire::write_string(out, 1, &self.scenario_name);
        proto_wire::write_string(out, 2, &self.scenario_hash);
        proto_wire::write_int64(out, 3, self.challenge_start_utc);
        proto_wire::write_uint32(out, 4, self.schema_version);
        let mut sub = Vec::new();
        self.profile.encode_proto(&mut sub);
        proto_wire::write_message(out, 5, &sub);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u32)]
pub enum PerfEventKind {
    Unspecified = 0,
    ShotFired = 1,
    TargetHit = 2,
    TargetKill = 3,
    TargetSpawn = 4,
    Metric = 5,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerfEvent {
    pub timestamp_ms: i64,
    pub kind: PerfEventKind,
    pub target_name: String,
    pub damage: f32,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub distance_m: f32,
}

impl PerfEvent {
    pub fn encode_proto(&self, out: &mut Vec<u8>) {
        proto_wire::write_int64(out, 1, self.timestamp_ms);
        proto_wire::write_uint32(out, 2, self.kind as u32);
        proto_wire::write_string(out, 3, &self.target_name);
        proto_wire::write_float(out, 4, self.damage);
        proto_wire::write_float(out, 5, self.yaw_deg);
        proto_wire::write_float(out, 6, self.pitch_deg);
        proto_wire::write_float(out, 7, self.distance_m);
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PerformanceFile {
    pub header: PerfHeader,
    pub events: Vec<PerfEvent>,
}

impl PerformanceFile {
    pub fn encode_proto(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut hdr_buf = Vec::new();
        self.header.encode_proto(&mut hdr_buf);
        proto_wire::write_message(&mut out, 1, &hdr_buf);

        let mut ev_buf = Vec::new();
        for ev in &self.events {
            ev_buf.clear();
            ev.encode_proto(&mut ev_buf);
            proto_wire::write_repeated_message(&mut out, 2, &ev_buf);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MetricEvent {
    pub timestamp_ms: i64,
    pub crosshair_x: f32,
    pub crosshair_y: f32,
    pub overshots: i32,
    pub mbs_points: f32,
    pub target_size: f32,
    pub target_speed: f32,
    pub random_sens_scale: f32,
    pub smooth_sparc: f32,
}

impl MetricEvent {
    pub fn encode_proto(&self, out: &mut Vec<u8>) {
        proto_wire::write_int64(out, 1, self.timestamp_ms);
        proto_wire::write_float(out, 2, self.crosshair_x);
        proto_wire::write_float(out, 3, self.crosshair_y);
        proto_wire::write_int32(out, 4, self.overshots);
        proto_wire::write_float(out, 5, self.mbs_points);
        proto_wire::write_float(out, 6, self.target_size);
        proto_wire::write_float(out, 7, self.target_speed);
        proto_wire::write_float(out, 8, self.random_sens_scale);
        proto_wire::write_float(out, 9, self.smooth_sparc);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerformanceSession {
    pub schema_version: u32,
    pub scenario_name: String,
    pub events: Vec<MetricEvent>,
}

impl Default for PerformanceSession {
    fn default() -> Self {
        Self {
            schema_version: PERF_SCHEMA_VERSION,
            scenario_name: String::new(),
            events: Vec::new(),
        }
    }
}

impl PerformanceSession {
    pub fn encode_proto(&self) -> Vec<u8> {
        let mut out = Vec::new();
        proto_wire::write_uint32(&mut out, 1, self.schema_version);
        proto_wire::write_string(&mut out, 2, &self.scenario_name);
        let mut ev_buf = Vec::new();
        for ev in &self.events {
            ev_buf.clear();
            ev.encode_proto(&mut ev_buf);
            proto_wire::write_repeated_message(&mut out, 3, &ev_buf);
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Native Binary Replay (.calibre_replay, magic "CLBR")
// ---------------------------------------------------------------------------

pub const CALIBRE_REPLAY_MAGIC: &[u8; 4] = b"CLBR";
pub const CALIBRE_REPLAY_VERSION: u16 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibreReplayHeader {
    pub scenario_name: String,
    pub seed: u64,
    pub tick_rate_hz: u32,
    pub dpi: u32,
    pub cm_per_360: f64,
    pub hfov_deg: f64,
    pub start_utc_ns: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawMouseDeltaRecord {
    pub timestamp_ns: u64,
    pub dx: i32,
    pub dy: i32,
    pub button_flags: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ReplayEventKind {
    TargetSpawn {
        target_id: u32,
        pos: [f32; 3],
        radius: f32,
    },
    TargetHit {
        target_id: u32,
        pos: [f32; 3],
        damage: f32,
        is_headshot: bool,
    },
    TargetKill {
        target_id: u32,
        ttk_ms: f32,
    },
    ShotFired {
        yaw_rad: f32,
        pitch_rad: f32,
        is_hit: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReplayEvent {
    pub timestamp_ns: u64,
    pub kind: ReplayEventKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibreReplay {
    pub header: CalibreReplayHeader,
    pub mouse_deltas: Vec<RawMouseDeltaRecord>,
    pub events: Vec<ReplayEvent>,
}

impl CalibreReplay {
    pub fn encode(&self) -> Result<Vec<u8>, ReplayError> {
        let name_bytes = self.header.scenario_name.as_bytes();
        let name_len = u32::try_from(name_bytes.len())
            .map_err(|_| ReplayError("scenario_name length exceeds u32::MAX".to_string()))?;
        let delta_count = u32::try_from(self.mouse_deltas.len())
            .map_err(|_| ReplayError("mouse_deltas length exceeds u32::MAX".to_string()))?;
        let event_count = u32::try_from(self.events.len())
            .map_err(|_| ReplayError("events length exceeds u32::MAX".to_string()))?;

        let mut out = Vec::with_capacity(
            64 + name_bytes.len() + self.mouse_deltas.len() * 20 + self.events.len() * 28,
        );
        out.extend_from_slice(CALIBRE_REPLAY_MAGIC);
        out.extend_from_slice(&CALIBRE_REPLAY_VERSION.to_le_bytes());

        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&self.header.seed.to_le_bytes());
        out.extend_from_slice(&self.header.tick_rate_hz.to_le_bytes());
        out.extend_from_slice(&self.header.dpi.to_le_bytes());
        out.extend_from_slice(&self.header.cm_per_360.to_le_bytes());
        out.extend_from_slice(&self.header.hfov_deg.to_le_bytes());
        out.extend_from_slice(&self.header.start_utc_ns.to_le_bytes());

        out.extend_from_slice(&delta_count.to_le_bytes());
        for m in &self.mouse_deltas {
            out.extend_from_slice(&m.timestamp_ns.to_le_bytes());
            out.extend_from_slice(&m.dx.to_le_bytes());
            out.extend_from_slice(&m.dy.to_le_bytes());
            out.extend_from_slice(&m.button_flags.to_le_bytes());
        }

        out.extend_from_slice(&event_count.to_le_bytes());
        for ev in &self.events {
            out.extend_from_slice(&ev.timestamp_ns.to_le_bytes());
            match ev.kind {
                ReplayEventKind::TargetSpawn {
                    target_id,
                    pos,
                    radius,
                } => {
                    out.push(0);
                    out.extend_from_slice(&target_id.to_le_bytes());
                    for p in pos {
                        out.extend_from_slice(&p.to_le_bytes());
                    }
                    out.extend_from_slice(&radius.to_le_bytes());
                }
                ReplayEventKind::TargetHit {
                    target_id,
                    pos,
                    damage,
                    is_headshot,
                } => {
                    out.push(1);
                    out.extend_from_slice(&target_id.to_le_bytes());
                    for p in pos {
                        out.extend_from_slice(&p.to_le_bytes());
                    }
                    out.extend_from_slice(&damage.to_le_bytes());
                    out.push(u8::from(is_headshot));
                }
                ReplayEventKind::TargetKill { target_id, ttk_ms } => {
                    out.push(2);
                    out.extend_from_slice(&target_id.to_le_bytes());
                    out.extend_from_slice(&ttk_ms.to_le_bytes());
                }
                ReplayEventKind::ShotFired {
                    yaw_rad,
                    pitch_rad,
                    is_hit,
                } => {
                    out.push(3);
                    out.extend_from_slice(&yaw_rad.to_le_bytes());
                    out.extend_from_slice(&pitch_rad.to_le_bytes());
                    out.push(u8::from(is_hit));
                }
            }
        }

        Ok(out)
    }

    pub fn decode(data: &[u8]) -> Result<Self, ReplayError> {
        let mut r = ByteReader(data);
        let magic = r.take(4)?;
        if magic != CALIBRE_REPLAY_MAGIC {
            return Err(ReplayError("invalid .calibre_replay magic".to_string()));
        }
        let version = r.read_u16()?;
        if version != CALIBRE_REPLAY_VERSION {
            return Err(ReplayError(format!(
                "unsupported .calibre_replay version {version}"
            )));
        }

        let name_len = r.read_u32()? as usize;
        let name_bytes = r.take(name_len)?;
        let scenario_name = std::str::from_utf8(name_bytes)
            .map_err(|_| ReplayError("invalid UTF-8 scenario_name".to_string()))?
            .to_string();
        let header = CalibreReplayHeader {
            scenario_name,
            seed: r.read_u64()?,
            tick_rate_hz: r.read_u32()?,
            dpi: r.read_u32()?,
            cm_per_360: r.read_f64()?,
            hfov_deg: r.read_f64()?,
            start_utc_ns: r.read_i64()?,
        };

        let delta_count = r.read_u32()? as usize;
        if delta_count.saturating_mul(20) > r.remaining() {
            return Err(ReplayError("truncated mouse_deltas table".to_string()));
        }
        let mut mouse_deltas = Vec::with_capacity(delta_count);
        for _ in 0..delta_count {
            mouse_deltas.push(RawMouseDeltaRecord {
                timestamp_ns: r.read_u64()?,
                dx: r.read_i32()?,
                dy: r.read_i32()?,
                button_flags: r.read_u32()?,
            });
        }

        let event_count = r.read_u32()? as usize;
        if event_count.saturating_mul(9) > r.remaining() {
            return Err(ReplayError("truncated events table".to_string()));
        }
        let mut events = Vec::with_capacity(event_count);
        for _ in 0..event_count {
            let timestamp_ns = r.read_u64()?;
            let tag = r.read_u8()?;
            let kind = match tag {
                0 => ReplayEventKind::TargetSpawn {
                    target_id: r.read_u32()?,
                    pos: [r.read_f32()?, r.read_f32()?, r.read_f32()?],
                    radius: r.read_f32()?,
                },
                1 => ReplayEventKind::TargetHit {
                    target_id: r.read_u32()?,
                    pos: [r.read_f32()?, r.read_f32()?, r.read_f32()?],
                    damage: r.read_f32()?,
                    is_headshot: r.read_u8()? != 0,
                },
                2 => ReplayEventKind::TargetKill {
                    target_id: r.read_u32()?,
                    ttk_ms: r.read_f32()?,
                },
                3 => ReplayEventKind::ShotFired {
                    yaw_rad: r.read_f32()?,
                    pitch_rad: r.read_f32()?,
                    is_hit: r.read_u8()? != 0,
                },
                _ => {
                    return Err(ReplayError(format!("unknown replay event tag {tag}")));
                }
            };
            events.push(ReplayEvent { timestamp_ns, kind });
        }

        if r.remaining() != 0 {
            return Err(ReplayError(format!(
                "trailing {} bytes in .calibre_replay",
                r.remaining()
            )));
        }

        Ok(Self {
            header,
            mouse_deltas,
            events,
        })
    }
}

struct ByteReader<'a>(&'a [u8]);

impl<'a> ByteReader<'a> {
    fn remaining(&self) -> usize {
        self.0.len()
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], ReplayError> {
        if self.0.len() < n {
            return Err(ReplayError("unexpected EOF in .calibre_replay".to_string()));
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }

    fn read_u8(&mut self) -> Result<u8, ReplayError> {
        Ok(self.take(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, ReplayError> {
        let b: [u8; 2] = self.take(2)?.try_into().unwrap();
        Ok(u16::from_le_bytes(b))
    }

    fn read_u32(&mut self) -> Result<u32, ReplayError> {
        let b: [u8; 4] = self.take(4)?.try_into().unwrap();
        Ok(u32::from_le_bytes(b))
    }

    fn read_i32(&mut self) -> Result<i32, ReplayError> {
        let b: [u8; 4] = self.take(4)?.try_into().unwrap();
        Ok(i32::from_le_bytes(b))
    }

    fn read_u64(&mut self) -> Result<u64, ReplayError> {
        let b: [u8; 8] = self.take(8)?.try_into().unwrap();
        Ok(u64::from_le_bytes(b))
    }

    fn read_i64(&mut self) -> Result<i64, ReplayError> {
        let b: [u8; 8] = self.take(8)?.try_into().unwrap();
        Ok(i64::from_le_bytes(b))
    }

    fn read_f32(&mut self) -> Result<f32, ReplayError> {
        let b: [u8; 4] = self.take(4)?.try_into().unwrap();
        let v = f32::from_le_bytes(b);
        if !v.is_finite() {
            return Err(ReplayError("non-finite f32 in .calibre_replay".to_string()));
        }
        Ok(v)
    }

    fn read_f64(&mut self) -> Result<f64, ReplayError> {
        let b: [u8; 8] = self.take(8)?.try_into().unwrap();
        let v = f64::from_le_bytes(b);
        if !v.is_finite() {
            return Err(ReplayError("non-finite f64 in .calibre_replay".to_string()));
        }
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_varint(buf: &[u8], pos: &mut usize) -> u64 {
        let mut out = 0_u64;
        let mut shift = 0_u32;
        loop {
            let b = buf[*pos];
            *pos += 1;
            out |= ((b & 0x7F) as u64) << shift;
            if (b & 0x80) == 0 {
                return out;
            }
            shift += 7;
        }
    }

    fn scan_proto_fields(buf: &[u8]) -> Vec<(u32, u8, Vec<u8>)> {
        let mut pos = 0;
        let mut fields = Vec::new();
        while pos < buf.len() {
            let tag = decode_varint(buf, &mut pos);
            let field_num = (tag >> 3) as u32;
            let wire_type = (tag & 0x07) as u8;
            match wire_type {
                0 => {
                    let start = pos;
                    let _ = decode_varint(buf, &mut pos);
                    fields.push((field_num, wire_type, buf[start..pos].to_vec()));
                }
                2 => {
                    let len = decode_varint(buf, &mut pos) as usize;
                    let end = pos + len;
                    fields.push((field_num, wire_type, buf[pos..end].to_vec()));
                    pos = end;
                }
                5 => {
                    let end = pos + 4;
                    fields.push((field_num, wire_type, buf[pos..end].to_vec()));
                    pos = end;
                }
                other => panic!("unexpected wire type {other}"),
            }
        }
        fields
    }

    #[test]
    fn stats_csv_13_columns_and_escaping() {
        assert_eq!(STATS_CSV_HEADER.split(',').count(), 13);
        let csv = export_stats_csv(&[StatsCsvRow {
            kill: 1,
            timestamp_secs: 2.5,
            hit_count: 10,
            miss_count: 2,
            accuracy: 0.833333,
            damage_done: 100.0,
            damage_possible: 120.0,
            time_to_kill_secs: 0.45,
            avg_distance: 12.5,
            target_name: "Bot, Alpha".to_string(),
            weapon_name: "Rail".to_string(),
            player_health: 100.0,
            bot_health: 0.0,
        }]);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], STATS_CSV_HEADER);
        assert!(lines[1].contains("\"Bot, Alpha\""));
        assert_eq!(
            lines[1],
            "1,2.500,10,2,0.8333,100.00,120.00,0.450,12.500,\"Bot, Alpha\",Rail,100.0,0.0"
        );
    }

    #[test]
    fn perf_proto3_wire_encoding_matches_field_numbers_and_types() {
        let perf = PerformanceFile {
            header: PerfHeader {
                scenario_name: "1w6ts".to_string(),
                scenario_hash: "abc123".to_string(),
                challenge_start_utc: 1_733_560_000,
                schema_version: PERF_SCHEMA_VERSION,
                profile: ChallengeProfileSnapshot {
                    timelimit_secs: 60.0,
                    dpi: 800,
                    cm_per_360: 34.64,
                    hfov_deg: 103.0,
                    weapon_name: "Vandal".to_string(),
                },
            },
            events: vec![PerfEvent {
                timestamp_ms: 425,
                kind: PerfEventKind::TargetHit,
                target_name: "Sphere".to_string(),
                damage: 40.0,
                yaw_deg: 12.5,
                pitch_deg: -1.5,
                distance_m: 15.0,
            }],
        };

        let bytes = perf.encode_proto();
        let top = scan_proto_fields(&bytes);
        assert_eq!(top.len(), 2);
        assert_eq!((top[0].0, top[0].1), (1, WIRE_LEN));
        assert_eq!((top[1].0, top[1].1), (2, WIRE_LEN));

        let hdr_fields = scan_proto_fields(&top[0].2);
        assert_eq!(hdr_fields[0].0, 1);
        assert_eq!(hdr_fields[0].2, b"1w6ts");
        assert_eq!(hdr_fields[1].0, 2);
        assert_eq!(hdr_fields[1].2, b"abc123");
        assert_eq!((hdr_fields[2].0, hdr_fields[2].1), (3, WIRE_VARINT));
        assert_eq!((hdr_fields[3].0, hdr_fields[3].1), (4, WIRE_VARINT));
        assert_eq!(hdr_fields[3].2, vec![1]);
        assert_eq!((hdr_fields[4].0, hdr_fields[4].1), (5, WIRE_LEN));

        let prof_fields = scan_proto_fields(&hdr_fields[4].2);
        assert_eq!((prof_fields[0].0, prof_fields[0].1), (1, WIRE_FIXED32));
        assert_eq!(
            f32::from_le_bytes(prof_fields[0].2.clone().try_into().unwrap()),
            60.0
        );

        let session = PerformanceSession {
            schema_version: PERF_SCHEMA_VERSION,
            scenario_name: "Smoothbot".to_string(),
            events: vec![
                MetricEvent {
                    timestamp_ms: 1000,
                    crosshair_x: 12.5,
                    crosshair_y: -3.25,
                    overshots: 2,
                    mbs_points: 88.5,
                    target_size: 0.4,
                    target_speed: 3.5,
                    random_sens_scale: 1.15,
                    smooth_sparc: -1.65,
                },
                MetricEvent::default(),
            ],
        };
        let sess_fields = scan_proto_fields(&session.encode_proto());
        assert_eq!(sess_fields.len(), 4);
        assert_eq!((sess_fields[0].0, sess_fields[0].1), (1, WIRE_VARINT));
        assert_eq!(sess_fields[1].2, b"Smoothbot");
        assert_eq!((sess_fields[2].0, sess_fields[2].1), (3, WIRE_LEN));
        assert_eq!((sess_fields[3].0, sess_fields[3].1), (3, WIRE_LEN));
        assert!(sess_fields[3].2.is_empty());

        let ev_fields = scan_proto_fields(&sess_fields[2].2);
        assert_eq!(
            ev_fields
                .iter()
                .map(|(f, w, _)| (*f, *w))
                .collect::<Vec<_>>(),
            vec![
                (1, WIRE_VARINT),
                (2, WIRE_FIXED32),
                (3, WIRE_FIXED32),
                (4, WIRE_VARINT),
                (5, WIRE_FIXED32),
                (6, WIRE_FIXED32),
                (7, WIRE_FIXED32),
                (8, WIRE_FIXED32),
                (9, WIRE_FIXED32),
            ]
        );
        assert_eq!(ev_fields[3].2, vec![2]);
        assert_eq!(
            f32::from_le_bytes(ev_fields[8].2.clone().try_into().unwrap()),
            -1.65
        );

        let empty_perf = PerformanceFile {
            header: PerfHeader::default(),
            events: vec![PerfEvent {
                timestamp_ms: 0,
                kind: PerfEventKind::Unspecified,
                target_name: String::new(),
                damage: 0.0,
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                distance_m: 0.0,
            }],
        };
        let empty_top = scan_proto_fields(&empty_perf.encode_proto());
        assert!(
            empty_top
                .iter()
                .any(|(f, w, p)| *f == 2 && *w == WIRE_LEN && p.is_empty())
        );
    }

    #[test]
    fn calibre_replay_lossless_roundtrip_and_corruption_rejected() {
        let replay = CalibreReplay {
            header: CalibreReplayHeader {
                scenario_name: "Gridshot".to_string(),
                seed: 0xDEAD_BEEF_1234_5678,
                tick_rate_hz: 8000,
                dpi: 1600,
                cm_per_360: 28.5,
                hfov_deg: 103.0,
                start_utc_ns: 1_733_560_000_000_000_000,
            },
            mouse_deltas: vec![
                RawMouseDeltaRecord {
                    timestamp_ns: 125_000,
                    dx: -12,
                    dy: 4,
                    button_flags: 0,
                },
                RawMouseDeltaRecord {
                    timestamp_ns: 250_000,
                    dx: 7,
                    dy: -2,
                    button_flags: 1,
                },
            ],
            events: vec![
                ReplayEvent {
                    timestamp_ns: 100_000,
                    kind: ReplayEventKind::TargetSpawn {
                        target_id: 1,
                        pos: [1.0, 1.6, -10.0],
                        radius: 0.38,
                    },
                },
                ReplayEvent {
                    timestamp_ns: 250_000,
                    kind: ReplayEventKind::ShotFired {
                        yaw_rad: 0.1,
                        pitch_rad: -0.02,
                        is_hit: true,
                    },
                },
                ReplayEvent {
                    timestamp_ns: 250_000,
                    kind: ReplayEventKind::TargetHit {
                        target_id: 1,
                        pos: [1.0, 1.6, -10.0],
                        damage: 100.0,
                        is_headshot: false,
                    },
                },
                ReplayEvent {
                    timestamp_ns: 250_000,
                    kind: ReplayEventKind::TargetKill {
                        target_id: 1,
                        ttk_ms: 150.0,
                    },
                },
            ],
        };

        let bytes = replay.encode().unwrap();
        assert_eq!(&bytes[..4], b"CLBR");
        let decoded = CalibreReplay::decode(&bytes).unwrap();
        assert_eq!(decoded, replay);

        let mut bad_magic = bytes.clone();
        bad_magic[0] = b'X';
        assert!(CalibreReplay::decode(&bad_magic).is_err());
        assert!(CalibreReplay::decode(&bytes[..bytes.len() - 3]).is_err());

        // Non-finite header f64 and event f32 must be rejected on decode
        let mut nan_hdr = replay.clone();
        nan_hdr.header.cm_per_360 = f64::NAN;
        assert!(CalibreReplay::decode(&nan_hdr.encode().unwrap()).is_err());

        let mut inf_ev = replay;
        inf_ev.events[0].kind = ReplayEventKind::TargetSpawn {
            target_id: 1,
            pos: [1.0, 1.6, -10.0],
            radius: f32::INFINITY,
        };
        assert!(CalibreReplay::decode(&inf_ev.encode().unwrap()).is_err());
    }
}
