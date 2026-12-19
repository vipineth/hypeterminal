import { isPerpLike, type Market } from "./model";

export function getPositionDex(market: Market): string | undefined {
	return isPerpLike(market) ? market.dex.name : undefined;
}
