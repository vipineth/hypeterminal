import { Combobox as BaseCombobox } from "@base-ui/react/combobox";
import { Field } from "@base-ui/react/field";
import { CaretDownIcon, CheckIcon, MagnifyingGlassIcon, WarningCircleIcon, XIcon } from "@phosphor-icons/react";
import { cva, type VariantProps } from "class-variance-authority";
import * as React from "react";
import { DEFAULT_SIZE } from "./config";
import { cn } from "./utils";

const comboboxVariants = cva(
	[
		"group flex items-center w-full rounded-8 border transition-colors duration-150 motion-reduce:transition-none",
		"focus-within:border-stroke-focus",
		"data-disabled:border-stroke-disabled",
	],
	{
		variants: {
			size: {
				xxs: "py-0.5 px-1.5",
				xs: "py-1 px-2",
				sm: "py-1.5 px-2",
				md: "py-2 px-3",
				lg: "py-3 px-4",
			},
			error: {
				true: "border-stroke-error-strong bg-error-soft",
				false: "border-stroke-strong bg-background",
			},
			type: {
				single: "gap-2",
				multiple: "flex-wrap gap-1.5",
			},
		},
		defaultVariants: {
			size: "sm",
			error: false,
			type: "single",
		},
	},
);

interface ComboboxProps extends Omit<VariantProps<typeof comboboxVariants>, "size" | "type"> {
	label?: string;
	"aria-label"?: string;
	helperText?: string;
	placeholder?: string;
	options: string[];
	multiple?: boolean;
	errorMessage?: string;
	required?: boolean;
	disabled?: boolean;
	className?: string;
	id?: string;
	size?: "xxs" | "xs" | "sm" | "md" | "lg";
	value?: string | string[] | null;
	defaultValue?: string | string[] | null;
	onValueChange?: (value: string | string[] | null) => void;
}

type ComboboxFieldProps = ComboboxProps & { appearance: "combobox" | "autocomplete" };

const ComboboxField = React.forwardRef<HTMLDivElement, ComboboxFieldProps>(
	(
		{
			appearance,
			className,
			size: sizeProp,
			label,
			"aria-label": ariaLabel,
			helperText,
			placeholder = appearance === "autocomplete" ? "Start typing to search" : "Select an option",
			options,
			multiple = false,
			error,
			errorMessage,
			required = false,
			disabled = false,
			id,
			value,
			defaultValue,
			onValueChange,
		},
		ref,
	) => {
		const size = sizeProp ?? DEFAULT_SIZE;
		const reactId = React.useId();
		const inputId = id ?? reactId;
		const filter = BaseCombobox.useFilter();
		const [query, setQuery] = React.useState("");
		const [internalMultiValue, setInternalMultiValue] = React.useState<string[]>(
			multiple && Array.isArray(defaultValue) ? defaultValue : [],
		);

		const multiValue = value === undefined ? internalMultiValue : Array.isArray(value) ? value : [];
		const hasChips = multiple && multiValue.length > 0;

		const filteredOptions = query ? options.filter((opt) => filter.contains(opt, query)) : options;

		function handleValueChange(newValue: string | string[] | null) {
			if (multiple && Array.isArray(newValue)) {
				setInternalMultiValue(newValue);
			}
			onValueChange?.(newValue);
		}

		const comboboxProps = {
			disabled,
			required,
			openOnInputClick: true,
			onInputValueChange: (val: string) => setQuery(val),
			onOpenChange: (open: boolean) => {
				if (open) setQuery("");
			},
		};

		const renderInputGroup = (
			<BaseCombobox.InputGroup
				className={cn(
					comboboxVariants({
						size,
						error,
						type: multiple ? "multiple" : "single",
					}),
				)}
			>
				{appearance === "autocomplete" && (
					<MagnifyingGlassIcon
						size={size === "sm" ? 16 : 20}
						weight="bold"
						className="shrink-0 text-icon group-data-disabled:text-icon-disabled"
					/>
				)}
				{hasChips && (
					<BaseCombobox.Chips className="contents">
						{multiValue.map((val) => (
							<BaseCombobox.Chip
								key={val}
								className="inline-flex items-center gap-1 rounded-4 bg-brand-soft px-2 py-0.5 text-xs text-fg"
							>
								{val}
								<BaseCombobox.ChipRemove
									aria-label={`Remove ${val}`}
									className="shrink-0 cursor-pointer text-icon hover:text-fg"
								>
									<XIcon size={12} weight="bold" />
								</BaseCombobox.ChipRemove>
							</BaseCombobox.Chip>
						))}
					</BaseCombobox.Chips>
				)}
				<BaseCombobox.Input
					id={inputId}
					aria-label={ariaLabel}
					placeholder={hasChips ? "" : placeholder}
					className={cn(
						"flex-1 min-w-0 bg-transparent outline-none",
						size === "lg" ? "text-sm" : "text-xs",
						multiple && "min-w-16",
						"text-fg placeholder:text-fg-muted",
						"data-disabled:text-fg-disabled data-disabled:placeholder:text-fg-disabled",
					)}
				/>
				{hasChips && (
					<BaseCombobox.Clear aria-label="Clear selection" className="shrink-0 cursor-pointer text-icon hover:text-fg">
						<XIcon size={16} weight="bold" />
					</BaseCombobox.Clear>
				)}
				{appearance === "combobox" && !hasChips && (
					<CaretDownIcon
						size={16}
						weight="bold"
						className="shrink-0 text-icon transition-transform duration-150 motion-reduce:transition-none group-data-popup-open:rotate-180 group-data-disabled:text-icon-disabled"
					/>
				)}
			</BaseCombobox.InputGroup>
		);

		const renderPopup = (
			<BaseCombobox.Portal>
				<BaseCombobox.Positioner sideOffset={4} className="z-[var(--z-dropdown)]">
					<BaseCombobox.Popup className="max-h-64 overflow-auto bg-surface p-1 shadow-overlay rounded-12 border border-stroke-weak transition-[opacity,transform] duration-150 ease-out motion-reduce:transition-none origin-(--transform-origin) data-starting-style:opacity-0 data-starting-style:scale-95 data-ending-style:opacity-0 data-ending-style:scale-95">
						<BaseCombobox.List>
							{filteredOptions.map((option) => (
								<BaseCombobox.Item
									key={option}
									value={option}
									className={cn(
										"group/item flex items-center gap-2 px-3 py-2 text-fg rounded-8 cursor-pointer select-none data-highlighted:bg-fill-hover",
										size === "lg" ? "text-sm" : "text-xs",
									)}
								>
									{multiple && (
										<span className="inline-flex items-center justify-center size-4 rounded-4 border shrink-0 transition-colors border-stroke-strong group-data-selected/item:bg-fill-selected group-data-selected/item:border-stroke-selected">
											<BaseCombobox.ItemIndicator>
												<CheckIcon size={10} weight="bold" className="text-fg-inverse" />
											</BaseCombobox.ItemIndicator>
										</span>
									)}
									<span className="flex-1">{option}</span>
									{!multiple && (
										<BaseCombobox.ItemIndicator>
											<CheckIcon size={16} weight="bold" className="text-brand" />
										</BaseCombobox.ItemIndicator>
									)}
								</BaseCombobox.Item>
							))}
							<BaseCombobox.Empty className="px-3 py-2 text-xs text-fg-muted">No results found</BaseCombobox.Empty>
						</BaseCombobox.List>
					</BaseCombobox.Popup>
				</BaseCombobox.Positioner>
			</BaseCombobox.Portal>
		);

		return (
			<Field.Root
				className={cn("flex flex-col gap-1", className)}
				invalid={error === true}
				disabled={disabled}
				ref={ref}
			>
				{label && (
					<label htmlFor={inputId} className="text-xs font-semibold text-fg">
						{label}
						{required && <span className="text-error"> *</span>}
					</label>
				)}
				{helperText && <Field.Description className="text-xs text-fg-muted">{helperText}</Field.Description>}

				{multiple ? (
					<BaseCombobox.Root<string, true>
						multiple
						{...comboboxProps}
						value={value !== undefined ? multiValue : undefined}
						defaultValue={Array.isArray(defaultValue) ? defaultValue : undefined}
						onValueChange={handleValueChange}
					>
						{renderInputGroup}
						{renderPopup}
					</BaseCombobox.Root>
				) : (
					<BaseCombobox.Root<string>
						{...comboboxProps}
						value={value !== undefined ? (value as string | null) : undefined}
						defaultValue={defaultValue !== undefined && !Array.isArray(defaultValue) ? defaultValue : undefined}
						onValueChange={handleValueChange}
					>
						{renderInputGroup}
						{renderPopup}
					</BaseCombobox.Root>
				)}

				{error && errorMessage && (
					<Field.Error match className="flex items-center gap-1">
						<WarningCircleIcon size={16} weight="fill" className="shrink-0 text-icon-error" />
						<span className="text-xs text-error">{errorMessage}</span>
					</Field.Error>
				)}
			</Field.Root>
		);
	},
);

ComboboxField.displayName = "ComboboxField";

const Combobox = React.forwardRef<HTMLDivElement, ComboboxProps>((props, ref) => (
	<ComboboxField {...props} ref={ref} appearance="combobox" />
));

Combobox.displayName = "Combobox";

export type { ComboboxProps };
export { Combobox, ComboboxField, comboboxVariants };
