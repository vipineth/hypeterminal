import { useLingui } from "@lingui/react";
import { useMemo } from "react";
import { type LocaleCode, type NumberFormatLocale, resolveNumberFormatLocale } from "@/config/i18n";
import { createDecimalFormatter } from "@/lib/format";

export function useMarketFormatters(
	numberFormatLocale: NumberFormatLocale,
	priceDecimals: number,
	sizeDecimals: number,
	compactSizes = false,
) {
	const { i18n } = useLingui();
	const locale = resolveNumberFormatLocale(numberFormatLocale, i18n.locale as LocaleCode);
	return useMemo(
		() => ({
			price: createDecimalFormatter(locale, priceDecimals),
			size: createDecimalFormatter(locale, sizeDecimals, compactSizes),
		}),
		[locale, priceDecimals, sizeDecimals, compactSizes],
	);
}

export type MarketFormatters = ReturnType<typeof useMarketFormatters>;
