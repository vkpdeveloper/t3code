import { TextInput as NativeTextInput, type TextInputProps } from "nitro-ui-renderer";

import { useAppearanceTypography } from "./fonts.ts";
import { useTextRoles } from "./typography.ts";

const SINGLE_LINE_HEIGHT = 44;

/**
 * The renderer's text field in the app's font, at the reader's text size. A single line's `height`
 * is its least height: Android also scales the text by the system's font size, which only the
 * native field can measure, so the field grows instead of cutting its text.
 */
export function TextInput(props: TextInputProps) {
  const size = useTextRoles();
  const { regular } = useAppearanceTypography().uiFonts;
  const { layout } = props;
  return (
    <NativeTextInput
      {...(regular === undefined ? {} : { font: regular })}
      fontSize={size("body")}
      {...props}
      {...(props.multiline === true
        ? {}
        : {
            layout: {
              ...layout,
              height: undefined,
              minHeight: layout?.height ?? layout?.minHeight ?? SINGLE_LINE_HEIGHT,
            },
          })}
    />
  );
}
