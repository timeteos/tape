import { errorAlert } from "@/src/components/BugReport";
import { useState } from "react";
import { Alert } from "react-native";

import { tapeMobileClient } from "./client";
import type { TagDto } from "./types";
import { errorMessage } from "./useAppSnapshot";

/** The longest tag name and tag description the core accepts. */
export const MAX_TAG_NAME_CHARS = 64;
export const MAX_TAG_DESCRIPTION_CHARS = 240;

/** A tag name as the core takes it: trimmed. */
export const normalizeTagName = (text: string) => text.trim();

/** A tag description as the core takes it: its whitespace collapsed to single spaces. */
export const normalizeTagDescription = (text: string) => text.split(/\s+/).filter(Boolean).join(" ");

/** The characters of a text as the core counts them: Unicode code points, not UTF-16 units. */
export const charCount = (text: string) => [...text].length;

/** Asks to delete a tag, which leaves its tracks in the library; on yes, deletes it. */
export function confirmDeleteTag(tag: TagDto) {
  Alert.alert(
    `Delete tag "${tag.name}"?`,
    "The tag is deleted on all your devices. Its tracks stay in the library.",
    [
      { text: "Cancel", style: "cancel" },
      {
        text: "Delete tag",
        style: "destructive",
        onPress: () => {
          tapeMobileClient.deleteTag(tag.id).catch(showFailure);
        },
      },
    ],
  );
}

/** Shows the failure of an action. */
function showFailure(error: unknown) {
  errorAlert("Tape", errorMessage(error));
}

/**
 * Why `text` cannot be sent as the core checks it, `null` when it can: too
 * long, counted in characters as the core counts them; empty, unless
 * `allowEmpty`.
 */
export function tagTextProblem(
  text: string,
  maxLength: number,
  normalize: (text: string) => string,
  allowEmpty: boolean,
): string | null {
  const count = charCount(normalize(text));
  if (count > maxLength) return `Too long: ${count} of ${maxLength} characters.`;
  if (count === 0 && !allowEmpty) return "The name cannot be empty.";
  return null;
}

/**
 * A tag's name being typed, checked as the core checks it: `value` is the
 * text as the core takes it (normalized), `problem` why it cannot be sent
 * (too long, or empty), and `tooLong` whether that is to be told at once.
 */
export function useTagText({
  maxLength,
  normalize,
}: {
  maxLength: number;
  normalize: (text: string) => string;
}) {
  const [text, setText] = useState("");
  const value = normalize(text);
  const tooLong = charCount(value) > maxLength;
  const problem = tagTextProblem(text, maxLength, normalize, false);
  return { text, setText, value, problem, tooLong };
}
