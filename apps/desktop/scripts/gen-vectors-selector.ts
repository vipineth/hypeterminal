import { DEFAULT_FAVORITE_MARKETS } from "@/config/app";
import { PERP_CATEGORIES } from "@/config/markets";
import { categoryMapping } from "@/config/tokens";

// The market selector's static tables, read by ht-desktop at compile time.
export function selectorVectors() {
	return {
		categoryMapping,
		defaultFavorites: [...DEFAULT_FAVORITE_MARKETS],
		perpCategories: PERP_CATEGORIES,
	};
}
