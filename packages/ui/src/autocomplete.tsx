import * as React from "react";
import { ComboboxField, type ComboboxProps, comboboxVariants } from "./combobox";

type AutocompleteProps = ComboboxProps;

const Autocomplete = React.forwardRef<HTMLDivElement, AutocompleteProps>((props, ref) => (
	<ComboboxField {...props} ref={ref} appearance="autocomplete" />
));

Autocomplete.displayName = "Autocomplete";

export type { AutocompleteProps };
export { Autocomplete, comboboxVariants as autocompleteVariants };
