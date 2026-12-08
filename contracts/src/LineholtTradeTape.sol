// SPDX-License-Identifier: MIT
pragma solidity 0.8.24;

/// @notice Attests the recorder's sequence of paper executions. Signers are off-chain attributions.
contract LineholtTradeTape {
    struct FillData {
        bytes32 fillId;
        uint8 outcome;
        uint8 side;
        uint8 price;
        uint64 shares;
        bytes32 makerTag;
        bytes32 takerTag;
        address signer;
        bytes32 orderDigest;
    }

    address public immutable recorder;
    mapping(bytes32 marketId => uint64) public lastSeq;
    mapping(bytes32 fillId => bool) public recorded;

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
    event Batch(bytes32 indexed marketId, uint64 firstSeq, uint64 lastSeq, bytes32 root);

    error Unauthorized();
    error InvalidBatch();
    error WrongSequence();
    error InvalidFill();
    error DuplicateFill();

    constructor(address recorder_) {
        if (recorder_ == address(0)) revert Unauthorized();
        recorder = recorder_;
    }

    function recordBatch(bytes32 marketId, uint64 firstSeq, FillData[] calldata fills) public {
        if (msg.sender != recorder) revert Unauthorized();
        if (marketId == bytes32(0) || fills.length == 0 || fills.length > 50) revert InvalidBatch();
        if (uint256(firstSeq) != uint256(lastSeq[marketId]) + 1) revert WrongSequence();
        uint64 end = firstSeq + uint64(fills.length - 1);
        bytes32[] memory nodes = new bytes32[](fills.length);
        for (uint256 i; i < fills.length; ++i) {
            FillData calldata f = fills[i];
            if (
                f.fillId == 0 || f.outcome > 1 || f.side > 1 || f.price == 0 || f.price >= 100 || f.shares == 0
                    || f.makerTag == 0 || f.takerTag == 0 || (f.signer == address(0)) != (f.orderDigest == 0)
            ) {
                revert InvalidFill();
            }
            if (recorded[f.fillId]) revert DuplicateFill();
            recorded[f.fillId] = true;
            uint64 seq = firstSeq + uint64(i);
            nodes[i] = keccak256(abi.encode(marketId, seq, f));
            emit Fill(
                marketId,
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
            );
        }
        lastSeq[marketId] = end;
        for (uint256 n = nodes.length; n > 1; n = (n + 1) / 2) {
            for (uint256 i; i < n; i += 2) {
                bytes32 a = nodes[i];
                bytes32 b = i + 1 < n ? nodes[i + 1] : a;
                nodes[i / 2] = a < b ? keccak256(abi.encodePacked(a, b)) : keccak256(abi.encodePacked(b, a));
            }
        }
        emit Batch(marketId, firstSeq, end, nodes[0]);
    }
}
