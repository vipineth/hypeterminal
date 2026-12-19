import { PERSISTED_QUERY_PREFIX } from "@hypeterminal/hl-react/hooks/useInfo";
import { defaultShouldDehydrateQuery, type Query } from "@tanstack/react-query";

export function shouldPersistQuery(query: Query) {
	return query.queryKey[0] === PERSISTED_QUERY_PREFIX && defaultShouldDehydrateQuery(query);
}
