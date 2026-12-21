//! Test helpers mirroring the Java Photon protocol helpers.

#![allow(dead_code)]

use anyhow::Result;

use openpnp::photon::protocol::{Command, ErrorTypes, Packet, PacketBuilder, PhotonBusInterface};

pub const UUID: &str = "FFEEDDCCBBAA998877665544";
pub const UUID_BYTES: [u8; 12] = [
    0xFF, 0xEE, 0xDD, 0xCC, 0xBB, 0xAA, 0x99, 0x88, 0x77, 0x66, 0x55, 0x44,
];

pub const TIMEOUT: &str = "TIMEOUT";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestBusErrorKind {
    NoPacketMocking,
    AssertionFailed,
}

#[derive(Debug)]
pub struct TestBusError {
    kind: TestBusErrorKind,
    message: String,
}

impl TestBusError {
    fn new(kind: TestBusErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn kind(&self) -> TestBusErrorKind {
        self.kind
    }
}

impl std::fmt::Display for TestBusError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for TestBusError {}

pub fn error_kind(error: &anyhow::Error) -> Option<TestBusErrorKind> {
    error.downcast_ref::<TestBusError>().map(TestBusError::kind)
}

pub fn assert_no_mocking<T: std::fmt::Debug>(result: Result<T>) {
    let error = result.expect_err("expected a TestBus NoPacketMocking error");
    assert_eq!(
        error_kind(&error),
        Some(TestBusErrorKind::NoPacketMocking),
        "{error}"
    );
}

pub fn assert_assertion_failed<T: std::fmt::Debug>(result: Result<T, TestBusError>) {
    let error = result.expect_err("expected a TestBus assertion failure");
    assert_eq!(error.kind(), TestBusErrorKind::AssertionFailed, "{error}");
}

pub struct TestBusReply {
    response: Option<Packet>,
    packet_specified: bool,
}

impl TestBusReply {
    pub fn reply(&mut self, response: Packet) {
        self.response = Some(response);
        self.packet_specified = true;
    }

    pub fn timeout(&mut self) {
        self.response = None;
        self.packet_specified = true;
    }
}

#[derive(Default)]
pub struct TestBus {
    replies: Vec<(Packet, TestBusReply)>,
    calls: Vec<Packet>,
    mocked_packets: Vec<Packet>,
}

impl TestBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn when_packet(&mut self, packet: &Packet) -> &mut TestBusReply {
        let packet = packet.clone();
        self.mocked_packets.push(packet.clone());
        if let Some(index) = self
            .replies
            .iter()
            .position(|(mock, _)| packets_match(mock, &packet))
        {
            return &mut self.replies[index].1;
        }
        self.replies.push((
            packet,
            TestBusReply {
                response: None,
                packet_specified: false,
            },
        ));
        &mut self.replies.last_mut().expect("just pushed reply").1
    }

    pub fn when<C: Command>(&mut self, command: &C) -> &mut TestBusReply {
        let packet = command.to_packet().expect("test command packet");
        self.when_packet(&packet)
    }

    pub fn send_packet(&mut self, command_packet: Packet) -> Result<Option<Packet>> {
        self.calls.push(command_packet.clone());
        let Some((_, reply)) = self
            .replies
            .iter_mut()
            .find(|(mock, _)| packets_match(mock, &command_packet))
        else {
            return Err(TestBusError::new(
                TestBusErrorKind::NoPacketMocking,
                "Command packet did not match any requested mock.",
            )
            .into());
        };
        if !reply.packet_specified {
            return Err(TestBusError::new(
                TestBusErrorKind::NoPacketMocking,
                "Packet sent was specified but no reply given.",
            )
            .into());
        }
        let Some(response) = reply.response.as_mut() else {
            return Ok(None);
        };
        response.packet_id = command_packet.packet_id;
        Ok(Some(response.clone()))
    }

    pub fn verify_packet(&self, expected: &Packet) -> Result<Verification<'_>, TestBusError> {
        let mut verification = Verification {
            calls: &self.calls,
            index: 0,
        };
        verification.then_packet(expected)?;
        Ok(verification)
    }

    pub fn verify<C: Command>(&self, command: &C) -> Result<Verification<'_>, TestBusError> {
        let packet = command.to_packet().expect("test command packet");
        self.verify_packet(&packet)
    }

    pub fn verify_nothing_sent(&self) -> Result<(), TestBusError> {
        Verification {
            calls: &self.calls,
            index: 0,
        }
        .nothing_else_sent()
    }

    pub fn verify_in_mocked_order(&self) -> Result<(), TestBusError> {
        let mut verification = Verification {
            calls: &self.calls,
            index: 0,
        };
        for packet in &self.mocked_packets {
            verification.then_packet(packet)?;
        }
        verification.nothing_else_sent()
    }
}

impl PhotonBusInterface for TestBus {
    fn send(&mut self, command_packet: Packet) -> Result<Option<Packet>> {
        self.send_packet(command_packet)
    }
}

#[derive(Debug)]
pub struct Verification<'a> {
    calls: &'a [Packet],
    index: usize,
}

impl Verification<'_> {
    pub fn then<C: Command>(&mut self, command: &C) -> Result<(), TestBusError> {
        let packet = command.to_packet().expect("test command packet");
        self.then_packet(&packet)
    }

    pub fn then_packet(&mut self, expected: &Packet) -> Result<(), TestBusError> {
        let mut expected_copy = expected.clone();
        let Some(actual) = self.calls.get(self.index) else {
            return Err(TestBusError::new(
                TestBusErrorKind::AssertionFailed,
                format!(
                    "No more calls on this test bus, but wanted {}",
                    expected_copy.to_byte_string()
                ),
            ));
        };
        let expected_string = expected.clone().to_byte_string();
        let actual_string = actual.clone().to_byte_string();
        if actual_string != expected_string {
            return Err(TestBusError::new(
                TestBusErrorKind::AssertionFailed,
                format!(
                    "Did not find expected packet: expected {expected_string}, actual {actual_string}"
                ),
            ));
        }
        self.index += 1;
        Ok(())
    }

    pub fn nothing_else_sent(&self) -> Result<(), TestBusError> {
        if self.calls.len() > self.index {
            let how_many_more = self.calls.len() - self.index;
            let mut builder = format!(
                "There {} still {how_many_more} more call{}:\n",
                if how_many_more == 1 { "is" } else { "are" },
                if how_many_more == 1 { "" } else { "s" }
            );
            for packet in &self.calls[self.index..] {
                let mut packet = packet.clone();
                builder.push_str(&format!("- {}\n", packet.to_byte_string()));
            }
            return Err(TestBusError::new(
                TestBusErrorKind::AssertionFailed,
                builder,
            ));
        }
        Ok(())
    }

    pub fn has_more(&self) -> bool {
        self.index < self.calls.len()
    }
}

fn packets_match(mock: &Packet, packet: &Packet) -> bool {
    mock.to_address == packet.to_address
        && mock.from_address == packet.from_address
        && mock.payload_length == packet.payload_length
        && mock.payload.len() == packet.payload.len()
        && mock.payload == packet.payload
}

pub struct Responses {
    to_address: u8,
    pub errors: ErrorResponses,
    pub get_feeder_id: GetFeederIdResponses,
    pub initialize_feeder: InitializeFeederResponses,
    pub get_version: GetVersionResponses,
    pub move_feed_forward: MoveFeedForwardResponses,
    pub move_feed_backward: MoveFeedBackwardResponses,
    pub move_feed_status: MoveFeedStatusResponses,
    pub get_feeder_address: GetFeederAddressResponses,
    pub identify_feeder: IdentifyFeederResponses,
    pub program_feeder_floor: ProgramFeederFloorResponses,
}

impl Responses {
    pub fn new(to_address: u8) -> Self {
        Self {
            to_address,
            errors: ErrorResponses { to_address },
            get_feeder_id: GetFeederIdResponses { to_address },
            initialize_feeder: InitializeFeederResponses { to_address },
            get_version: GetVersionResponses { to_address },
            move_feed_forward: MoveFeedForwardResponses { to_address },
            move_feed_backward: MoveFeedBackwardResponses { to_address },
            move_feed_status: MoveFeedStatusResponses { to_address },
            get_feeder_address: GetFeederAddressResponses { to_address },
            identify_feeder: IdentifyFeederResponses { to_address },
            program_feeder_floor: ProgramFeederFloorResponses { to_address },
        }
    }

    pub fn timeout(&self) -> String {
        TIMEOUT.to_owned()
    }
}

pub struct ErrorResponses {
    to_address: u8,
}

impl ErrorResponses {
    pub fn wrong_feeder_uuid(&self, feeder_address: u8, uuid: &str) -> Packet {
        PacketBuilder::response(self.to_address, feeder_address)
            .put_error(ErrorTypes::WrongFeederUuid)
            .put_uuid(uuid)
            .expect("valid UUID")
            .to_packet()
    }

    pub fn could_not_reach(&self, feeder_address: u8) -> Packet {
        PacketBuilder::response(self.to_address, feeder_address)
            .put_error(ErrorTypes::CouldNotReach)
            .to_packet()
    }

    pub fn uninitialized_feeder(&self, feeder_address: u8, uuid: &str) -> Packet {
        PacketBuilder::response(self.to_address, feeder_address)
            .put_error(ErrorTypes::UninitializedFeeder)
            .put_uuid(uuid)
            .expect("valid UUID")
            .to_packet()
    }

    pub fn timeout(&self) -> String {
        TIMEOUT.to_owned()
    }
}

macro_rules! ok_response {
    ($name:ident) => {
        pub struct $name {
            to_address: u8,
        }

        impl $name {
            pub fn ok(&self, feeder_address: u8) -> Packet {
                PacketBuilder::response(self.to_address, feeder_address)
                    .put_ok()
                    .to_packet()
            }
        }
    };
}

ok_response!(MoveFeedStatusResponses);
ok_response!(GetFeederAddressResponses);
ok_response!(IdentifyFeederResponses);
ok_response!(ProgramFeederFloorResponses);

pub struct GetFeederIdResponses {
    to_address: u8,
}

impl GetFeederIdResponses {
    pub fn ok(&self, feeder_address: u8, uuid: &str) -> Packet {
        PacketBuilder::response(self.to_address, feeder_address)
            .put_ok()
            .put_uuid(uuid)
            .expect("valid UUID")
            .to_packet()
    }
}

pub struct InitializeFeederResponses {
    to_address: u8,
}

impl InitializeFeederResponses {
    pub fn ok(&self, feeder_address: u8, uuid: &str) -> Packet {
        PacketBuilder::response(self.to_address, feeder_address)
            .put_ok()
            .put_uuid(uuid)
            .expect("valid UUID")
            .to_packet()
    }
}

pub struct GetVersionResponses {
    to_address: u8,
}

impl GetVersionResponses {
    pub fn ok(&self, feeder_address: u8, version: u8) -> Packet {
        PacketBuilder::response(self.to_address, feeder_address)
            .put_ok()
            .put_byte(version)
            .to_packet()
    }
}

pub struct MoveFeedForwardResponses {
    to_address: u8,
}

impl MoveFeedForwardResponses {
    pub fn ok(&self, feeder_address: u8, expected_time_to_feed: u16) -> Packet {
        PacketBuilder::response(self.to_address, feeder_address)
            .put_ok()
            .put_uint16(expected_time_to_feed)
            .to_packet()
    }
}

pub struct MoveFeedBackwardResponses {
    to_address: u8,
}

impl MoveFeedBackwardResponses {
    pub fn ok(&self, feeder_address: u8, expected_time_to_feed: u16) -> Packet {
        PacketBuilder::response(self.to_address, feeder_address)
            .put_ok()
            .put_uint16(expected_time_to_feed)
            .to_packet()
    }
}
