// SPDX-License-Identifier: MIT
pragma solidity 0.8.24;

import {LineholtReceipts} from "../src/LineholtReceipts.sol";

interface Broadcast {
    function startBroadcast() external;
    function stopBroadcast() external;
}

/// @notice Foundry selects the sender from the operator's external signing configuration.
contract DeployReceipts {
    Broadcast private constant VM = Broadcast(address(uint160(uint256(keccak256("hevm cheat code")))));
    uint256 private constant ARBITRUM_SEPOLIA = 421614;
    error WrongChain(uint256 actual);
    error EmptyRecorder();

    function run(address recorder) external returns (LineholtReceipts deployed) {
        if (block.chainid != ARBITRUM_SEPOLIA) revert WrongChain(block.chainid);
        if (recorder == address(0)) revert EmptyRecorder();
        VM.startBroadcast();
        deployed = new LineholtReceipts(recorder);
        VM.stopBroadcast();
    }
}
