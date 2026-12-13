import { Platform, TextInput } from "react-native";

import { AppText } from "./AppText";

/**
 * Text the reader can select part of. iOS Text only selects all of itself, so iOS shows a
 * read-only text view; Android Text selects ranges itself.
 */
export function SelectableTextBlock(props: { readonly text: string }) {
  if (Platform.OS === "ios") {
    return (
      <TextInput
        value={props.text}
        editable={false}
        multiline
        scrollEnabled={false}
        className="p-0 font-sans text-base leading-normal text-foreground"
        selectionColorClassName="accent-focus/32"
      />
    );
  }
  return (
    <AppText selectable className="text-base leading-normal">
      {props.text}
    </AppText>
  );
}
