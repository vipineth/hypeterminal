import { Slider } from "@hypeterminal/ui";
import { t } from "@lingui/core/macro";

interface Props {
	value: number;
	onChange: (value: number) => void;
	max: number;
	disabled?: boolean;
	className?: string;
}

export function LeverageSlider({ value, onChange, max, disabled, className }: Props) {
	return (
		<Slider
			aria-label={t`Leverage`}
			className={className}
			value={value}
			onValueChange={(v) => onChange(v as number)}
			min={1}
			max={max}
			step={1}
			disabled={disabled}
		/>
	);
}
