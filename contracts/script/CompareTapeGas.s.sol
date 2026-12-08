// SPDX-License-Identifier: MIT
pragma solidity 0.8.24;
import {LineholtTradeTape} from "../src/LineholtTradeTape.sol";
import {RecoveryComparator} from "../test/LineholtTradeTape.t.sol";

interface LocalGasVm {
    function startBroadcast(address) external;
    function stopBroadcast() external;
    function sign(uint256, bytes32) external pure returns (uint8, bytes32, bytes32);
    function addr(uint256) external pure returns (address);
}

/// @notice Produces two independent synthetic 31337 transactions for receipt-level gas comparisons.
contract CompareTapeGas {
    LocalGasVm private constant VM = LocalGasVm(address(uint160(uint256(keccak256("hevm cheat code")))));

    function run(address localSender) external {
        require(block.chainid == 31337 && localSender != address(0), "local development only");
        LineholtTradeTape.FillData[] memory a = new LineholtTradeTape.FillData[](10);
        RecoveryComparator.Signature[] memory s = new RecoveryComparator.Signature[](10);
        for (uint256 i; i < a.length; ++i) {
            uint256 fixtureKey = uint256(keccak256(abi.encode("isolated-test-fixture", i)));
            bytes32 digest = keccak256(abi.encode("fixture intent", i));
            a[i] = LineholtTradeTape.FillData(
                keccak256(abi.encode("id", i)),
                1,
                0,
                42,
                3,
                keccak256("maker"),
                keccak256("taker"),
                VM.addr(fixtureKey),
                digest
            );
            (s[i].v, s[i].r, s[i].s) = VM.sign(fixtureKey, digest);
        }
        bytes32 market = keccak256("test-market");
        VM.startBroadcast(localSender);
        RecoveryComparator plain = new RecoveryComparator(localSender);
        RecoveryComparator recovered = new RecoveryComparator(localSender);
        plain.recordBatch(market, 1, a);
        recovered.recordWithRecovery(market, 1, a, s);
        VM.stopBroadcast();
    }
}
