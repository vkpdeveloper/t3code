import { useCommitOnBlur } from "~/hooks/useCommitOnBlur";
import { Input, type InputProps } from "./input";
import { Textarea, type TextareaProps } from "./textarea";

export type DraftInputProps = Omit<InputProps, "value" | "onChange" | "defaultValue"> & {
  readonly value: string;
  readonly onCommit: (next: string) => void;
  readonly normalizeDraft?: (previous: string, next: string) => string;
};

/** Commit drafts without settings-wide rerenders or server round trips per keystroke. */
export function DraftInput({ value, onCommit, normalizeDraft, ...rest }: DraftInputProps) {
  const bag = useCommitOnBlur(value, onCommit, normalizeDraft);
  return <Input {...rest} {...bag} />;
}

/** The same for longer text, where Enter starts a new line. */
export function DraftTextarea({
  value,
  onCommit,
  ...rest
}: Omit<TextareaProps, "value" | "onChange" | "defaultValue"> & {
  readonly value: string;
  readonly onCommit: (next: string) => void;
}) {
  const { onKeyDown: _commitOnEnter, ...bag } = useCommitOnBlur<HTMLTextAreaElement>(
    value,
    onCommit,
  );
  return <Textarea {...rest} {...bag} />;
}
