// SPDX-License-Identifier: MIT
pragma solidity 0.8.24;

import {LineholtReceipts} from "../src/LineholtReceipts.sol";
import {DeployReceipts} from "../script/DeployReceipts.s.sol";

interface TestVM {
    function warp(uint256 timestamp) external;
    function prank(address caller) external;
    function expectRevert(bytes4 selector) external;
    function expectRevert(bytes calldata data) external;
    function expectEmit(bool checkFirst, bool checkSecond, bool checkThird, bool checkData, address emitter) external;
    function chainId(uint256 newChainId) external;
}

contract LineholtReceiptsTest {
    TestVM private constant VM = TestVM(address(uint160(uint256(keccak256("hevm cheat code")))));
    uint64 private constant NOW = 1_800_000_000;
    bytes32 private fixtureMarket;
    bytes32 private fixtureZone;
    bytes32 private fixturePerimeter;
    bytes32 private fixtureEvidence;
    LineholtReceipts private registry;

    event ReceiptRecorded(
        bytes32 indexed marketId,
        LineholtReceipts.Outcome outcome,
        bytes32 zoneSha256,
        bytes32 perimeterSha256,
        bytes32 evidenceSha256,
        uint64 settledAt
    );

    function setUp() external {
        VM.warp(NOW);
        fixtureMarket = sha256("private rehearsal instance A");
        fixtureZone = sha256("test zone bytes");
        fixturePerimeter = sha256("test perimeter bytes");
        fixtureEvidence = sha256("test evidence bytes");

        registry = new LineholtReceipts(address(this));
    }

    function testConstructorEstablishesRecorder() external {
        require(registry.recorder() == address(this));
        VM.expectRevert(LineholtReceipts.InvalidRecorder.selector);
        new LineholtReceipts(address(0));
    }

    function testOnlyDesignatedRecorderMayWriteEvenWhenDeployerIsDifferent() external {
        LineholtReceipts second = new LineholtReceipts(address(registry));
        VM.expectRevert(LineholtReceipts.UnauthorizedRecorder.selector);
        second.recordReceipt(
            fixtureMarket, LineholtReceipts.Outcome.Yes, fixtureZone, fixturePerimeter, fixtureEvidence, NOW
        );
        require(!second.hasReceipt(fixtureMarket));
        VM.prank(address(registry));
        second.recordReceipt(
            fixtureMarket, LineholtReceipts.Outcome.Yes, fixtureZone, fixturePerimeter, fixtureEvidence, NOW
        );
        require(second.hasReceipt(fixtureMarket));
    }

    function testCommitmentsMatchEventAndPublicRead() external {
        VM.expectEmit(true, false, false, true, address(registry));
        emit ReceiptRecorded(
            fixtureMarket, LineholtReceipts.Outcome.Void, fixtureZone, fixturePerimeter, fixtureEvidence, NOW
        );
        registry.recordReceipt(
            fixtureMarket, LineholtReceipts.Outcome.Void, fixtureZone, fixturePerimeter, fixtureEvidence, NOW
        );
        VM.prank(address(registry));
        (LineholtReceipts.Outcome outcome, bytes32 zone, bytes32 perimeter, bytes32 evidence, uint64 settledAt) =
            registry.getReceipt(fixtureMarket);
        require(outcome == LineholtReceipts.Outcome.Void && settledAt == NOW);
        require(zone == fixtureZone && perimeter == fixturePerimeter && evidence == fixtureEvidence);
    }

    function testExactRetryAndChangedOutcomeBothPreserveOriginal() external {
        registry.recordReceipt(
            fixtureMarket, LineholtReceipts.Outcome.No, fixtureZone, fixturePerimeter, fixtureEvidence, NOW - 1
        );
        bytes memory duplicate = abi.encodeWithSelector(LineholtReceipts.AlreadyRecorded.selector, fixtureMarket);
        VM.expectRevert(duplicate);
        registry.recordReceipt(
            fixtureMarket, LineholtReceipts.Outcome.No, fixtureZone, fixturePerimeter, fixtureEvidence, NOW - 1
        );
        VM.expectRevert(duplicate);
        registry.recordReceipt(
            fixtureMarket, LineholtReceipts.Outcome.Yes, fixtureZone, fixturePerimeter, fixtureEvidence, NOW
        );
        (LineholtReceipts.Outcome outcome,,,, uint64 settledAt) = registry.getReceipt(fixtureMarket);
        require(outcome == LineholtReceipts.Outcome.No && settledAt == NOW - 1);
    }

    function testMissingIdAndAllThreeEmptyCommitments() external {
        VM.expectRevert(abi.encodeWithSelector(LineholtReceipts.UnknownMarket.selector, fixtureMarket));
        registry.getReceipt(fixtureMarket);
        VM.expectRevert(LineholtReceipts.EmptyMarketId.selector);
        registry.recordReceipt(
            bytes32(0), LineholtReceipts.Outcome.No, fixtureZone, fixturePerimeter, fixtureEvidence, NOW
        );
        VM.expectRevert(LineholtReceipts.EmptyCommitment.selector);
        registry.recordReceipt(
            fixtureMarket, LineholtReceipts.Outcome.No, bytes32(0), fixturePerimeter, fixtureEvidence, NOW
        );
        VM.expectRevert(LineholtReceipts.EmptyCommitment.selector);
        registry.recordReceipt(
            fixtureMarket, LineholtReceipts.Outcome.No, fixtureZone, bytes32(0), fixtureEvidence, NOW
        );
        VM.expectRevert(LineholtReceipts.EmptyCommitment.selector);
        registry.recordReceipt(
            fixtureMarket, LineholtReceipts.Outcome.No, fixtureZone, fixturePerimeter, bytes32(0), NOW
        );
        require(!registry.hasReceipt(fixtureMarket));
    }

    function testFutureAndZeroTimesAreRejected() external {
        VM.expectRevert(LineholtReceipts.InvalidSettlementTime.selector);
        registry.recordReceipt(
            fixtureMarket, LineholtReceipts.Outcome.Yes, fixtureZone, fixturePerimeter, fixtureEvidence, 0
        );
        VM.expectRevert(LineholtReceipts.InvalidSettlementTime.selector);
        registry.recordReceipt(
            fixtureMarket, LineholtReceipts.Outcome.Yes, fixtureZone, fixturePerimeter, fixtureEvidence, NOW + 1
        );
        require(!registry.hasReceipt(fixtureMarket));
    }

    function testFuzzOutOfRangeOutcomesDoNotCreateAReceipt(uint8 sample) external {
        uint8 outsideEnum = uint8(3 + uint256(sample) % 253);
        (bool accepted,) = address(registry)
            .call(
                abi.encodeWithSelector(
                    LineholtReceipts.recordReceipt.selector,
                    fixtureMarket,
                    outsideEnum,
                    fixtureZone,
                    fixturePerimeter,
                    fixtureEvidence,
                    NOW
                )
            );
        require(!accepted && !registry.hasReceipt(fixtureMarket));
    }

    function testFuzzSeparateMarketRoundTrips(bytes32 salt, uint8 sample, uint64 timeInput, bytes32 evidenceInput)
        external
    {
        bytes32 market = sha256(abi.encode("settlement instance", salt));
        bytes32 evidence = sha256(abi.encode(evidenceInput));
        uint64 time = 1 + (timeInput % NOW);
        LineholtReceipts.Outcome selected = LineholtReceipts.Outcome(sample % 3);
        registry.recordReceipt(
            fixtureMarket, LineholtReceipts.Outcome.Void, fixtureZone, fixturePerimeter, fixtureEvidence, NOW
        );
        registry.recordReceipt(market, selected, fixtureZone, fixturePerimeter, evidence, time);
        (LineholtReceipts.Outcome stored, bytes32 zone, bytes32 perimeter, bytes32 storedEvidence, uint64 storedTime) =
            registry.getReceipt(market);
        require(stored == selected && storedTime == time);
        require(zone == fixtureZone && perimeter == fixturePerimeter && storedEvidence == evidence);
        (LineholtReceipts.Outcome first,,, bytes32 firstEvidence,) = registry.getReceipt(fixtureMarket);
        require(first == LineholtReceipts.Outcome.Void && firstEvidence == fixtureEvidence);
    }

    function testDeploymentGuardRejectsOtherChainsAndEmptyRecorderBeforeSigning() external {
        DeployReceipts deployer = new DeployReceipts();
        VM.chainId(1);
        VM.expectRevert(abi.encodeWithSelector(DeployReceipts.WrongChain.selector, uint256(1)));
        deployer.run(address(this));
        VM.chainId(421614);
        VM.expectRevert(DeployReceipts.EmptyRecorder.selector);
        deployer.run(address(0));
    }
}
