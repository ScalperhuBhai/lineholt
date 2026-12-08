// SPDX-License-Identifier: MIT
pragma solidity 0.8.24;
import {LineholtTradeTape} from "../src/LineholtTradeTape.sol";

interface TapeBroadcast {
    function startBroadcast() external;
    function stopBroadcast() external;
}

contract DeployTape {
    TapeBroadcast private constant VM = TapeBroadcast(address(uint160(uint256(keccak256("hevm cheat code")))));

    function run(uint256 expectedChain, address recorder) external returns (LineholtTradeTape deployed) {
        require((expectedChain == 421614 || expectedChain == 31337) && block.chainid == expectedChain, "wrong chain");
        require(recorder != address(0), "empty recorder");
        VM.startBroadcast();
        deployed = new LineholtTradeTape(recorder);
        VM.stopBroadcast();
    }
}
