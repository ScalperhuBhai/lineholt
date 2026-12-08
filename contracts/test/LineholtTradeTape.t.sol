// SPDX-License-Identifier: MIT
pragma solidity 0.8.24;
import {LineholtTradeTape} from "../src/LineholtTradeTape.sol";
import {DeployTape} from "../script/DeployTape.s.sol";

interface TapeTestVm {
    function expectRevert(bytes4) external;
    function expectEmit(bool, bool, bool, bool, address) external;
    function prank(address) external;
    function addr(uint256) external pure returns (address);
    function sign(uint256, bytes32) external pure returns (uint8, bytes32, bytes32);
    function chainId(uint256) external;
}

contract RecoveryComparator is LineholtTradeTape {
    constructor(address actor) LineholtTradeTape(actor) {}

    struct Signature {
        uint8 v;
        bytes32 r;
        bytes32 s;
    }

    function recordWithRecovery(
        bytes32 market,
        uint64 first,
        FillData[] calldata fills,
        Signature[] calldata signatures
    ) external {
        require(signatures.length == fills.length);
        for (uint256 i; i < fills.length; ++i) {
            Signature calldata s = signatures[i];
            require(fills[i].signer != address(0) && ecrecover(fills[i].orderDigest, s.v, s.r, s.s) == fills[i].signer);
        }
        recordBatch(market, first, fills);
    }
}

contract LineholtTradeTapeTest {
    TapeTestVm private constant VM = TapeTestVm(address(uint160(uint256(keccak256("hevm cheat code")))));
    bytes32 private constant MARKET = keccak256("test-market");
    LineholtTradeTape private tape;
    event Batch(bytes32 indexed marketId, uint64 firstSeq, uint64 lastSeq, bytes32 root);
    event Fill(
        bytes32 indexed marketId,
        uint64 indexed seq,
        bytes32 indexed fillId,
        uint8 outcome,
        uint8 side,
        uint8 price,
        uint64 shares,
        bytes32 makerTag,
        bytes32 takerTag,
        address signer,
        bytes32 orderDigest
    );
    event log_named_uint(string key, uint256 val);

    function setUp() public {
        tape = new LineholtTradeTape(address(this));
    }

    function fillsOf(uint256 n) private pure returns (LineholtTradeTape.FillData[] memory a) {
        a = new LineholtTradeTape.FillData[](n);
        for (uint256 i; i < n; ++i) {
            a[i] = LineholtTradeTape.FillData(
                keccak256(abi.encode("id", i)), 1, 0, 42, 3, keccak256("maker"), keccak256("taker"), address(0), 0
            );
        }
    }

    function leaf(uint64 seq, LineholtTradeTape.FillData memory f) internal pure returns (bytes32) {
        return keccak256(
            abi.encode(
                MARKET,
                seq,
                f.fillId,
                f.outcome,
                f.side,
                f.price,
                f.shares,
                f.makerTag,
                f.takerTag,
                f.signer,
                f.orderDigest
            )
        );
    }

    function pair(bytes32 a, bytes32 b) private pure returns (bytes32) {
        return a < b ? keccak256(abi.encode(a, b)) : keccak256(abi.encode(b, a));
    }

    function testThreeLeavesMatchIndependentFlatEncodingAndAllEvents() public {
        LineholtTradeTape.FillData[] memory a = fillsOf(3);
        for (uint64 i; i < 3; i++) {
            LineholtTradeTape.FillData memory f = a[i];
            VM.expectEmit(true, true, true, true, address(tape));
            emit Fill(
                MARKET,
                i + 1,
                f.fillId,
                f.outcome,
                f.side,
                f.price,
                f.shares,
                f.makerTag,
                f.takerTag,
                f.signer,
                f.orderDigest
            );
        }
        VM.expectEmit(true, false, false, true, address(tape));
        emit Batch(MARKET, 1, 3, pair(pair(leaf(1, a[0]), leaf(2, a[1])), pair(leaf(3, a[2]), leaf(3, a[2]))));
        tape.recordBatch(MARKET, 1, a);
        require(tape.lastSeq(MARKET) == 3 && tape.recorded(a[2].fillId));
    }

    function testRejectsPermissionSequenceAndDuplicateAtomically() public {
        LineholtTradeTape.FillData[] memory f = fillsOf(2);
        VM.prank(address(99));
        VM.expectRevert(LineholtTradeTape.Unauthorized.selector);
        tape.recordBatch(MARKET, 1, f);
        VM.expectRevert(LineholtTradeTape.WrongSequence.selector);
        tape.recordBatch(MARKET, 2, f);
        f[1].fillId = f[0].fillId;
        VM.expectRevert(LineholtTradeTape.DuplicateFill.selector);
        tape.recordBatch(MARKET, 1, f);
        require(tape.lastSeq(MARKET) == 0 && !tape.recorded(f[0].fillId));
        f = fillsOf(1);
        tape.recordBatch(MARKET, 1, f);
        VM.expectRevert(LineholtTradeTape.WrongSequence.selector);
        tape.recordBatch(MARKET, 1, f);
        VM.expectRevert(LineholtTradeTape.DuplicateFill.selector);
        tape.recordBatch(keccak256("other"), 1, f);
    }

    function testLimitsAndFields() public {
        VM.expectRevert(LineholtTradeTape.InvalidBatch.selector);
        tape.recordBatch(MARKET, 1, fillsOf(0));
        VM.expectRevert(LineholtTradeTape.InvalidBatch.selector);
        tape.recordBatch(MARKET, 1, fillsOf(51));
        LineholtTradeTape.FillData[] memory f = fillsOf(1);
        f[0].signer = address(1);
        VM.expectRevert(LineholtTradeTape.InvalidFill.selector);
        tape.recordBatch(MARKET, 1, f);
        f[0].signer = address(0);
        f[0].price = 100;
        VM.expectRevert(LineholtTradeTape.InvalidFill.selector);
        tape.recordBatch(MARKET, 1, f);
        f = fillsOf(50);
        tape.recordBatch(MARKET, 1, f);
        require(tape.lastSeq(MARKET) == 50);
    }

    function testDeployGuard() public {
        VM.chainId(1);
        DeployTape d = new DeployTape();
        (bool ok,) = address(d).call(abi.encodeCall(d.run, (421614, address(this))));
        require(!ok);
        (ok,) = address(d).call(abi.encodeCall(d.run, (1, address(this))));
        require(!ok);
    }

    function intrinsic(bytes memory data) private pure returns (uint256 g) {
        g = 21000;
        for (uint256 i; i < data.length; i++) {
            g += data[i] == 0 ? 4 : 16;
        }
    }

    function cost(address target, bytes memory data) private returns (uint256) {
        // Compute intrinsic separately. The call bracket measures execution plus CALL overhead.
        uint256 before = gasleft();
        (bool ok,) = target.call(data);
        uint256 consumed = before - gasleft();
        require(ok);
        return consumed + intrinsic(data);
    }

    function testGasTenSignedFillsRecorderVsRecovery() public {
        RecoveryComparator plain = new RecoveryComparator(address(this));
        RecoveryComparator checked = new RecoveryComparator(address(this));
        LineholtTradeTape.FillData[] memory a = fillsOf(10);
        RecoveryComparator.Signature[] memory ss = new RecoveryComparator.Signature[](10);
        for (uint256 i; i < 10; i++) {
            uint256 fixtureKey = uint256(keccak256(abi.encode("isolated-test-fixture", i)));
            a[i].signer = VM.addr(fixtureKey);
            a[i].orderDigest = keccak256(abi.encode("fixture intent", i));
            (ss[i].v, ss[i].r, ss[i].s) = VM.sign(fixtureKey, a[i].orderDigest);
        }
        bytes memory direct = abi.encodeCall(plain.recordBatch, (MARKET, 1, a));
        bytes memory verified = abi.encodeCall(checked.recordWithRecovery, (MARKET, 1, a, ss));
        uint256 directGas = cost(address(plain), direct);
        uint256 recoveredGas = cost(address(checked), verified);
        emit log_named_uint("Recorder 10 signed fills, execution plus intrinsic calldata gas", directGas);
        emit log_named_uint("Recovery 10 signed fills, execution plus intrinsic calldata gas", recoveredGas);
        require(recoveredGas > directGas && plain.lastSeq(MARKET) == checked.lastSeq(MARKET));
    }
}
