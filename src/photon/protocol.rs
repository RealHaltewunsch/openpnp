//! Photon feeder wire protocol.
//!
//! The port follows the Java protocol classes: 5-byte header (to address, from
//! address, packet id, payload length, CRC8-107), a bounded payload, and
//! uppercase hex strings for actuator transport.

use anyhow::{Result, bail};

/// Error codes carried by Photon response packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorTypes {
    None,
    WrongFeederUuid,
    CouldNotReach,
    UninitializedFeeder,
    FeedingInProgress,
    Unknown,
}

impl ErrorTypes {
    pub fn from_id(id: u8) -> Self {
        match id {
            0x00 => Self::None,
            0x01 => Self::WrongFeederUuid,
            0x02 => Self::CouldNotReach,
            0x03 => Self::UninitializedFeeder,
            0x04 => Self::FeedingInProgress,
            _ => Self::Unknown,
        }
    }

    pub fn id(self) -> u8 {
        match self {
            Self::None => 0x00,
            Self::WrongFeederUuid => 0x01,
            Self::CouldNotReach => 0x02,
            Self::UninitializedFeeder => 0x03,
            Self::FeedingInProgress => 0x04,
            Self::Unknown => 0xFF,
        }
    }
}

fn crc8_107(bytes: &[u8]) -> u8 {
    let mut crc: u32 = 0;
    for &data in bytes {
        crc ^= u32::from(data) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc ^= 0x1070 << 3;
            }
            crc <<= 1;
            crc &= 0xFFFF;
        }
    }
    ((crc >> 8) & 0xFF) as u8
}

/// One Photon protocol packet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Packet {
    pub to_address: u8,
    pub from_address: u8,
    pub packet_id: u8,
    pub payload_length: u8,
    pub crc: u8,
    pub payload: Vec<u8>,
}

impl Packet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn calculate_crc(&mut self) {
        self.payload_length = self.payload.len() as u8;
        let mut bytes = Vec::with_capacity(4 + self.payload.len());
        bytes.extend_from_slice(&[
            self.to_address,
            self.from_address,
            self.packet_id,
            self.payload_length,
        ]);
        bytes.extend_from_slice(&self.payload);
        self.crc = crc8_107(&bytes);
    }

    pub fn to_byte_string(&mut self) -> String {
        self.calculate_crc();
        let mut result = format!(
            "{:02X}{:02X}{:02X}{:02X}{:02X}",
            self.to_address, self.from_address, self.packet_id, self.payload_length, self.crc
        );
        for data in &self.payload {
            result.push_str(&format!("{data:02X}"));
        }
        result
    }

    pub fn uuid(&self, starting_at_index: usize) -> Option<String> {
        let slice = self
            .payload
            .get(starting_at_index..starting_at_index.checked_add(12)?)?;
        use std::fmt::Write as _;
        let mut result = String::with_capacity(slice.len() * 2);
        for byte in slice {
            let _ = write!(&mut result, "{byte:02X}");
        }
        Some(result)
    }

    pub fn uint16(&self, starting_at_index: usize) -> Option<u16> {
        let first = *self.payload.get(starting_at_index)?;
        let second = *self.payload.get(starting_at_index.checked_add(1)?)?;
        Some((u16::from(first) << 8) | u16::from(second))
    }

    /// Decode a hex packet string. Return `None` for timeouts, malformed
    /// strings, length mismatches and CRC mismatches.
    pub fn decode(packet_string: &str) -> Option<Packet> {
        if packet_string == "TIMEOUT" {
            return None;
        }
        if packet_string.len() % 2 != 0 || packet_string.len() < 10 {
            return None;
        }
        let mut data = Vec::with_capacity(packet_string.len() / 2);
        for pair in packet_string.as_bytes().chunks(2) {
            let pair = std::str::from_utf8(pair).ok()?;
            data.push(u8::from_str_radix(pair, 16).ok()?);
        }
        let payload_length = usize::from(data[3]);
        let real_payload_length = data.len().checked_sub(5)?;
        if payload_length != real_payload_length {
            return None;
        }
        let expected_crc = data[4];
        let mut packet = Packet {
            to_address: data[0],
            from_address: data[1],
            packet_id: data[2],
            payload_length: data[3],
            crc: 0,
            payload: data[5..].to_vec(),
        };
        packet.calculate_crc();
        if expected_crc != packet.crc {
            return None;
        }
        Some(packet)
    }
}

/// Builder for command and response packets.
#[derive(Clone, Debug)]
pub struct PacketBuilder {
    packet: Packet,
}

impl PacketBuilder {
    pub fn command(command_id: u8, to_address: u8) -> Self {
        Self::command_full(to_address, 0, 0, command_id)
    }

    pub fn command_full(to_address: u8, from_address: u8, packet_id: u8, command_id: u8) -> Self {
        let mut builder = Self::response(to_address, from_address);
        builder.packet.packet_id = packet_id;
        builder.put_byte(command_id)
    }

    pub fn response(to_address: u8, from_address: u8) -> Self {
        Self {
            packet: Packet {
                to_address,
                from_address,
                packet_id: 0,
                payload_length: 0,
                crc: 0,
                payload: Vec::new(),
            },
        }
    }

    pub fn put_byte(mut self, data: u8) -> Self {
        self.packet.payload.push(data);
        self
    }

    pub fn put_uint16(mut self, data: u16) -> Self {
        let bytes = data.to_be_bytes();
        self.packet.payload.push(bytes[0]);
        self.packet.payload.push(bytes[1]);
        self
    }

    pub fn put_uuid(mut self, uuid: &str) -> Result<Self> {
        if uuid.len() != 24 || !uuid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            bail!("Photon UUID must contain 24 hexadecimal characters");
        }
        for pair in uuid.as_bytes().chunks(2) {
            let pair = std::str::from_utf8(pair)?;
            let byte = u8::from_str_radix(pair, 16)?;
            self.packet.payload.push(byte);
        }
        Ok(self)
    }

    pub fn put_ok(self) -> Self {
        self.put_byte(ErrorTypes::None.id())
    }

    pub fn put_error(self, error: ErrorTypes) -> Self {
        self.put_byte(error.id())
    }

    pub fn to_packet(mut self) -> Packet {
        self.packet.calculate_crc();
        self.packet
    }
}

/// Actuator string transport used by the bus. Implementations send one hex
/// packet string and return the controller's reply string.
pub trait PhotonActuator {
    fn read(&mut self, command: &str) -> Result<String>;
}

impl<T: PhotonActuator + ?Sized> PhotonActuator for &mut T {
    fn read(&mut self, command: &str) -> Result<String> {
        (**self).read(command)
    }
}

/// Bus abstraction used by commands and feeder tests.
pub trait PhotonBusInterface {
    fn send(&mut self, command_packet: Packet) -> Result<Option<Packet>>;
}

/// Bus that exchanges hex packets through an actuator read command. Each send
/// assigns the next packet id modulo 256 and checks the echoed packet id.
pub struct PhotonBus<A> {
    from_address: u8,
    actuator: A,
    packet_id: u8,
}

impl<A> PhotonBus<A> {
    pub fn new(from_address: u8, actuator: A) -> Self {
        Self {
            from_address,
            actuator,
            packet_id: 0,
        }
    }

    fn next_packet_id(&mut self) -> u8 {
        let current = self.packet_id;
        self.packet_id = self.packet_id.wrapping_add(1);
        current
    }
}

impl<A: PhotonActuator> PhotonBusInterface for PhotonBus<A> {
    fn send(&mut self, mut command_packet: Packet) -> Result<Option<Packet>> {
        command_packet.from_address = self.from_address;
        command_packet.packet_id = self.next_packet_id();
        let response_string = self.actuator.read(&command_packet.to_byte_string())?;
        let Some(received) = Packet::decode(&response_string) else {
            return Ok(None);
        };
        if received.packet_id != command_packet.packet_id {
            return Ok(None);
        }
        Ok(Some(received))
    }
}

/// A Photon command that converts to a packet and decodes its response.
pub trait Command {
    type Response;

    fn to_packet(&self) -> Result<Packet>;

    fn decode_packet(&self, packet: &Packet) -> Self::Response;

    fn send(&self, bus: &mut dyn PhotonBusInterface) -> Result<Option<Self::Response>> {
        let packet = self.to_packet()?;
        match bus.send(packet)? {
            Some(response) => Ok(Some(self.decode_packet(&response))),
            None => Ok(None),
        }
    }
}

fn single_byte_response(packet: &Packet) -> (bool, u8, u8, Option<ErrorTypes>) {
    let valid = packet.payload_length == 1 && !packet.payload.is_empty();
    let error = if valid {
        Some(ErrorTypes::from_id(packet.payload[0]))
    } else {
        None
    };
    (valid, packet.to_address, packet.from_address, error)
}

fn uuid_response(packet: &Packet) -> (bool, u8, u8, Option<ErrorTypes>, Option<String>) {
    let valid = packet.payload_length == 13 && packet.payload.len() >= 13;
    let (error, uuid) = if valid {
        (Some(ErrorTypes::from_id(packet.payload[0])), packet.uuid(1))
    } else {
        (None, None)
    };
    (valid, packet.to_address, packet.from_address, error, uuid)
}

/// `GetFeederAddress` (`0xC0`) broadcast command.
pub struct GetFeederAddress {
    pub uuid: String,
}

impl GetFeederAddress {
    pub const COMMAND_ID: u8 = 0xC0;
    pub const BROADCAST_ID: u8 = 0xFF;

    pub fn new(uuid: impl Into<String>) -> Self {
        Self { uuid: uuid.into() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetFeederAddressResponse {
    pub valid: bool,
    pub to_address: u8,
    pub from_address: u8,
    pub error: Option<ErrorTypes>,
}

impl GetFeederAddressResponse {
    pub fn from_packet(packet: &Packet) -> Self {
        let (valid, to_address, from_address, error) = single_byte_response(packet);
        Self {
            valid,
            to_address,
            from_address,
            error,
        }
    }
}

impl Command for GetFeederAddress {
    type Response = GetFeederAddressResponse;

    fn to_packet(&self) -> Result<Packet> {
        Ok(PacketBuilder::command(Self::COMMAND_ID, Self::BROADCAST_ID)
            .put_uuid(&self.uuid)?
            .to_packet())
    }

    fn decode_packet(&self, packet: &Packet) -> Self::Response {
        Self::Response::from_packet(packet)
    }
}

/// `GetFeederId` (`0x01`) command.
pub struct GetFeederId {
    pub to_address: u8,
}

impl GetFeederId {
    pub const COMMAND_ID: u8 = 0x01;

    pub fn new(to_address: u8) -> Self {
        Self { to_address }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetFeederIdResponse {
    pub valid: bool,
    pub to_address: u8,
    pub from_address: u8,
    pub error: Option<ErrorTypes>,
    pub uuid: Option<String>,
}

impl GetFeederIdResponse {
    pub fn from_packet(packet: &Packet) -> Self {
        let (valid, to_address, from_address, error, uuid) = uuid_response(packet);
        Self {
            valid,
            to_address,
            from_address,
            error,
            uuid,
        }
    }
}

impl Command for GetFeederId {
    type Response = GetFeederIdResponse;

    fn to_packet(&self) -> Result<Packet> {
        Ok(PacketBuilder::command(Self::COMMAND_ID, self.to_address).to_packet())
    }

    fn decode_packet(&self, packet: &Packet) -> Self::Response {
        Self::Response::from_packet(packet)
    }
}

/// `GetVersion` (`0x03`) command.
pub struct GetVersion {
    pub to_address: u8,
}

impl GetVersion {
    pub const COMMAND_ID: u8 = 0x03;

    pub fn new(to_address: u8) -> Self {
        Self { to_address }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetVersionResponse {
    pub valid: bool,
    pub to_address: u8,
    pub from_address: u8,
    pub error: Option<ErrorTypes>,
}

impl GetVersionResponse {
    pub fn from_packet(packet: &Packet) -> Self {
        let (valid, to_address, from_address, error) = single_byte_response(packet);
        Self {
            valid,
            to_address,
            from_address,
            error,
        }
    }
}

impl Command for GetVersion {
    type Response = GetVersionResponse;

    fn to_packet(&self) -> Result<Packet> {
        Ok(PacketBuilder::command(Self::COMMAND_ID, self.to_address).to_packet())
    }

    fn decode_packet(&self, packet: &Packet) -> Self::Response {
        Self::Response::from_packet(packet)
    }
}

/// `IdentifyFeeder` (`0xC1`) broadcast command.
pub struct IdentifyFeeder {
    pub uuid: String,
}

impl IdentifyFeeder {
    pub const COMMAND_ID: u8 = 0xC1;
    pub const BROADCAST_ID: u8 = 0xFF;

    pub fn new(uuid: impl Into<String>) -> Self {
        Self { uuid: uuid.into() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentifyFeederResponse {
    pub valid: bool,
    pub to_address: u8,
    pub from_address: u8,
    pub error: Option<ErrorTypes>,
}

impl IdentifyFeederResponse {
    pub fn from_packet(packet: &Packet) -> Self {
        let (valid, to_address, from_address, error) = single_byte_response(packet);
        Self {
            valid,
            to_address,
            from_address,
            error,
        }
    }
}

impl Command for IdentifyFeeder {
    type Response = IdentifyFeederResponse;

    fn to_packet(&self) -> Result<Packet> {
        Ok(PacketBuilder::command(Self::COMMAND_ID, Self::BROADCAST_ID)
            .put_uuid(&self.uuid)?
            .to_packet())
    }

    fn decode_packet(&self, packet: &Packet) -> Self::Response {
        Self::Response::from_packet(packet)
    }
}

/// `InitializeFeeder` (`0x02`) command.
pub struct InitializeFeeder {
    pub to_address: u8,
    pub uuid: String,
}

impl InitializeFeeder {
    pub const COMMAND_ID: u8 = 0x02;

    pub fn new(to_address: u8, uuid: impl Into<String>) -> Self {
        Self {
            to_address,
            uuid: uuid.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitializeFeederResponse {
    pub valid: bool,
    pub to_address: u8,
    pub from_address: u8,
    pub error: Option<ErrorTypes>,
    pub uuid: Option<String>,
}

impl InitializeFeederResponse {
    pub fn from_packet(packet: &Packet) -> Self {
        let (valid, to_address, from_address, error, uuid) = uuid_response(packet);
        Self {
            valid,
            to_address,
            from_address,
            error,
            uuid,
        }
    }
}

impl Command for InitializeFeeder {
    type Response = InitializeFeederResponse;

    fn to_packet(&self) -> Result<Packet> {
        Ok(PacketBuilder::command(Self::COMMAND_ID, self.to_address)
            .put_uuid(&self.uuid)?
            .to_packet())
    }

    fn decode_packet(&self, packet: &Packet) -> Self::Response {
        Self::Response::from_packet(packet)
    }
}

/// `MoveFeedBackward` (`0x05`) command. Distance is in 0.1 mm units.
pub struct MoveFeedBackward {
    pub to_address: u8,
    pub distance: u8,
}

impl MoveFeedBackward {
    pub const COMMAND_ID: u8 = 0x05;

    pub fn new(to_address: u8, distance: u8) -> Self {
        Self {
            to_address,
            distance,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveFeedBackwardResponse {
    pub valid: bool,
    pub to_address: u8,
    pub from_address: u8,
    pub error: Option<ErrorTypes>,
    pub expected_time_to_feed: u16,
}

impl MoveFeedBackwardResponse {
    pub fn from_packet(packet: &Packet) -> Self {
        let valid = packet.payload_length == 3 && packet.payload.len() >= 3;
        let (error, expected_time_to_feed) = if valid {
            let error = ErrorTypes::from_id(packet.payload[0]);
            let expected = if error == ErrorTypes::None {
                packet.uint16(1).unwrap_or(0)
            } else {
                0
            };
            (Some(error), expected)
        } else {
            (None, 0)
        };
        Self {
            valid,
            to_address: packet.to_address,
            from_address: packet.from_address,
            error,
            expected_time_to_feed,
        }
    }
}

impl Command for MoveFeedBackward {
    type Response = MoveFeedBackwardResponse;

    fn to_packet(&self) -> Result<Packet> {
        Ok(PacketBuilder::command(Self::COMMAND_ID, self.to_address)
            .put_byte(self.distance)
            .to_packet())
    }

    fn decode_packet(&self, packet: &Packet) -> Self::Response {
        Self::Response::from_packet(packet)
    }
}

/// `MoveFeedForward` (`0x04`) command. Distance is in 0.1 mm units.
pub struct MoveFeedForward {
    pub to_address: u8,
    pub distance: u8,
}

impl MoveFeedForward {
    pub const COMMAND_ID: u8 = 0x04;

    pub fn new(to_address: u8, distance: u8) -> Self {
        Self {
            to_address,
            distance,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveFeedForwardResponse {
    pub valid: bool,
    pub to_address: u8,
    pub from_address: u8,
    pub error: Option<ErrorTypes>,
    pub expected_time_to_feed: u16,
}

impl MoveFeedForwardResponse {
    pub fn from_packet(packet: &Packet) -> Self {
        if packet.payload_length < 1 || packet.payload.is_empty() {
            return Self {
                valid: false,
                to_address: packet.to_address,
                from_address: packet.from_address,
                error: None,
                expected_time_to_feed: 0,
            };
        }
        let error = ErrorTypes::from_id(packet.payload[0]);
        let expected_time_to_feed = if error == ErrorTypes::None {
            packet.uint16(1).unwrap_or(0)
        } else {
            0
        };
        Self {
            valid: true,
            to_address: packet.to_address,
            from_address: packet.from_address,
            error: Some(error),
            expected_time_to_feed,
        }
    }
}

impl Command for MoveFeedForward {
    type Response = MoveFeedForwardResponse;

    fn to_packet(&self) -> Result<Packet> {
        Ok(PacketBuilder::command(Self::COMMAND_ID, self.to_address)
            .put_byte(self.distance)
            .to_packet())
    }

    fn decode_packet(&self, packet: &Packet) -> Self::Response {
        Self::Response::from_packet(packet)
    }
}

/// `MoveFeedStatus` (`0x06`) command.
pub struct MoveFeedStatus {
    pub to_address: u8,
}

impl MoveFeedStatus {
    pub const COMMAND_ID: u8 = 0x06;

    pub fn new(to_address: u8) -> Self {
        Self { to_address }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveFeedStatusResponse {
    pub valid: bool,
    pub to_address: u8,
    pub from_address: u8,
    pub error: Option<ErrorTypes>,
}

impl MoveFeedStatusResponse {
    pub fn from_packet(packet: &Packet) -> Self {
        let (valid, to_address, from_address, error) = single_byte_response(packet);
        Self {
            valid,
            to_address,
            from_address,
            error,
        }
    }
}

impl Command for MoveFeedStatus {
    type Response = MoveFeedStatusResponse;

    fn to_packet(&self) -> Result<Packet> {
        Ok(PacketBuilder::command(Self::COMMAND_ID, self.to_address).to_packet())
    }

    fn decode_packet(&self, packet: &Packet) -> Self::Response {
        Self::Response::from_packet(packet)
    }
}

/// `ProgramFeederFloorAddress` (`0xC2`) broadcast command.
pub struct ProgramFeederFloorAddress {
    pub uuid: String,
    pub floor_address: u8,
}

impl ProgramFeederFloorAddress {
    pub const COMMAND_ID: u8 = 0xC2;
    pub const BROADCAST_ID: u8 = 0xFF;

    pub fn new(uuid: impl Into<String>, floor_address: u8) -> Self {
        Self {
            uuid: uuid.into(),
            floor_address,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramFeederFloorAddressResponse {
    pub valid: bool,
    pub to_address: u8,
    pub from_address: u8,
    pub error: Option<ErrorTypes>,
}

impl ProgramFeederFloorAddressResponse {
    pub fn from_packet(packet: &Packet) -> Self {
        let (valid, to_address, from_address, error) = single_byte_response(packet);
        Self {
            valid,
            to_address,
            from_address,
            error,
        }
    }
}

impl Command for ProgramFeederFloorAddress {
    type Response = ProgramFeederFloorAddressResponse;

    fn to_packet(&self) -> Result<Packet> {
        Ok(PacketBuilder::command(Self::COMMAND_ID, Self::BROADCAST_ID)
            .put_uuid(&self.uuid)?
            .put_byte(self.floor_address)
            .to_packet())
    }

    fn decode_packet(&self, packet: &Packet) -> Self::Response {
        Self::Response::from_packet(packet)
    }
}

/// `UninitializedFeedersRespond` (`0xC3`) broadcast command.
#[derive(Clone, Copy, Debug, Default)]
pub struct UninitializedFeedersRespond;

impl UninitializedFeedersRespond {
    pub const COMMAND_ID: u8 = 0xC3;
    pub const BROADCAST_ID: u8 = 0xFF;

    pub fn new() -> Self {
        Self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UninitializedFeedersRespondResponse {
    pub valid: bool,
    pub to_address: u8,
    pub from_address: u8,
    pub error: Option<ErrorTypes>,
    pub uuid: Option<String>,
}

impl UninitializedFeedersRespondResponse {
    pub fn from_packet(packet: &Packet) -> Self {
        let (valid, to_address, from_address, error, uuid) = uuid_response(packet);
        Self {
            valid,
            to_address,
            from_address,
            error,
            uuid,
        }
    }
}

impl Command for UninitializedFeedersRespond {
    type Response = UninitializedFeedersRespondResponse;

    fn to_packet(&self) -> Result<Packet> {
        Ok(PacketBuilder::command(Self::COMMAND_ID, Self::BROADCAST_ID).to_packet())
    }

    fn decode_packet(&self, packet: &Packet) -> Self::Response {
        Self::Response::from_packet(packet)
    }
}
