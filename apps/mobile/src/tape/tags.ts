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

/** Asks to delete a tag, which leaves its tracks in the library; on yes, calls `onConfirm` and deletes. */
export function confirmDeleteTag(tag: TagDto, onConfirm: () => void) {
  Alert.alert(
    `Delete tag "${tag.name}"?`,
    "The tag is deleted on all your devices. Its tracks stay in the library.",
    [
      { text: "Cancel", style: "cancel" },
      {
        text: "Delete tag",
        style: "destructive",
        onPress: () => {
          onConfirm();
          tapeMobileClient.deleteTag(tag.id).catch(showFailure);
        },
      },
    ],
  );
}

/** Shows the failure of an action. */
export function showFailure(error: unknown) {
  Alert.alert("Tape", errorMessage(error));
}
