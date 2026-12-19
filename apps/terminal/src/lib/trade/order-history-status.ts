import { t } from "@lingui/core/macro";

export function formatOrderHistoryStatus(status: string): string {
	if (status === "outcomeSettledCanceled") return t`Canceled: Market settled`;
	return status;
}

export function isCanceledOrderHistoryStatus(status: string): boolean {
	return status === "canceled" || status === "outcomeSettledCanceled";
}
