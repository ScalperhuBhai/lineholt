// SPDX-License-Identifier: MIT
pragma solidity 0.8.24;

/// @notice Publishes the recorder's evidence commitments for completed paper settlements.
contract LineholtReceipts {
    enum Outcome {
        Yes,
        No,
        Void
    }

    struct Receipt {
        bytes32 zoneSha256;
        bytes32 perimeterSha256;
        bytes32 evidenceSha256;
        uint64 settledAt;
        Outcome outcome;
    }

    error InvalidRecorder();
    error UnauthorizedRecorder();
    error EmptyMarketId();
    error EmptyCommitment();
    error InvalidSettlementTime();
    error AlreadyRecorded(bytes32 marketId);
    error UnknownMarket(bytes32 marketId);

    event ReceiptRecorded(
        bytes32 indexed marketId,
        Outcome outcome,
        bytes32 zoneSha256,
        bytes32 perimeterSha256,
        bytes32 evidenceSha256,
        uint64 settledAt
    );

    address public immutable recorder;
    mapping(bytes32 => Receipt) private receipts;

    constructor(address recorder_) {
        if (recorder_ == address(0)) revert InvalidRecorder();
        recorder = recorder_;
    }

    /// @param marketId Unique key for this settlement instance.
    /// @param settledAt Paper engine's finalization time in Unix seconds.
    function recordReceipt(
        bytes32 marketId,
        Outcome outcome,
        bytes32 zoneSha256,
        bytes32 perimeterSha256,
        bytes32 evidenceSha256,
        uint64 settledAt
    ) external {
        if (msg.sender != recorder) revert UnauthorizedRecorder();
        if (marketId == bytes32(0)) revert EmptyMarketId();
        if (hasReceipt(marketId)) revert AlreadyRecorded(marketId);
        if (zoneSha256 == bytes32(0) || perimeterSha256 == bytes32(0) || evidenceSha256 == bytes32(0)) {
            revert EmptyCommitment();
        }
        if (settledAt == 0 || settledAt > block.timestamp) revert InvalidSettlementTime();

        receipts[marketId] = Receipt(zoneSha256, perimeterSha256, evidenceSha256, settledAt, outcome);
        emit ReceiptRecorded(marketId, outcome, zoneSha256, perimeterSha256, evidenceSha256, settledAt);
    }

    function hasReceipt(bytes32 marketId) public view returns (bool) {
        return receipts[marketId].settledAt != 0;
    }

    function getReceipt(bytes32 marketId)
        external
        view
        returns (Outcome outcome, bytes32 zoneSha256, bytes32 perimeterSha256, bytes32 evidenceSha256, uint64 settledAt)
    {
        Receipt storage entry = receipts[marketId];
        if (entry.settledAt == 0) revert UnknownMarket(marketId);
        return (entry.outcome, entry.zoneSha256, entry.perimeterSha256, entry.evidenceSha256, entry.settledAt);
    }
}
