// The rows of the pages here. They know under which key each setting is stored.
import { choices, type StoredName, storedAs } from "./entries";
import {
  MultipleSetting,
  SegmentedSetting,
  SelectSetting,
  SwitchSetting,
  useChoices,
} from "./rows";

interface Props<N extends StoredName = StoredName> {
  name: N;
  /** Message that says why it is not available. */
  unavailable?: string | false;
}
type WithChoices = StoredName & keyof typeof choices;

export const StoredSwitch = (props: Props & { command?: string; height?: number }) => (
  <SwitchSetting {...props} setting={storedAs[props.name]} />
);

export function StoredSelect(props: Props<WithChoices>) {
  const options = useChoices<string>(props.name, choices[props.name]);
  return <SelectSetting {...props} setting={storedAs[props.name]} options={options} />;
}

export function StoredSegments(props: Props<WithChoices>) {
  const options = useChoices<string>(props.name, choices[props.name]);
  return <SegmentedSetting {...props} setting={storedAs[props.name]} options={options} />;
}

export function StoredList(props: Props<WithChoices>) {
  const options = useChoices<string>(props.name, choices[props.name]);
  return <MultipleSetting {...props} setting={storedAs[props.name]} options={options} />;
}
