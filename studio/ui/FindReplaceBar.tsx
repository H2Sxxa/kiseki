import { createMotion, Text, View } from "nsh";
import { Collapsible, Input, type EditorSearchResult } from "nsh/base";
import { t } from "nsh/i18n";
import { Button, Card, Icon, IconButton, Tooltip } from "nsh-m3";
import {
  CHEVRON_RIGHT,
  CLOSE,
  EXPAND_LESS,
  EXPAND_MORE,
  FIND_REPLACE,
  SWAP_HORIZ,
} from "nsh-m3/icons/outlined";
import { M3_MOTION, M3_SPRING } from "./motion";

export interface FindReplaceBarProps {
  query: () => string;
  onQueryChange: (value: string) => void;
  replaceText: () => string;
  onReplaceTextChange: (value: string) => void;
  replaceOpen: () => boolean;
  onToggleReplace: () => void;
  caseSensitive: () => boolean;
  onToggleCaseSensitive: () => void;
  wholeWord: () => boolean;
  onToggleWholeWord: () => void;
  regex: () => boolean;
  onToggleRegex: () => void;
  searchResult: () => EditorSearchResult;
  onFindNext: () => void;
  onFindPrevious: () => void;
  onReplace: () => void;
  onReplaceAll: () => void;
  onClose: () => void;
}

/**
 * Floating Material 3 Expressive Ctrl+F / Ctrl+H Find & Replace bar for `CodeEditor`.
 *
 * Keeps `<Input>` elements outside reactive query/result closures so typing never
 * remounts the widget or steals keyboard focus.
 */
export function FindReplaceBar(props: FindReplaceBarProps) {
  const enterMotion = createMotion({
    enter: M3_MOTION.menuEnter,
    spring: M3_SPRING.fastSpatial,
  });

  const hasQuery = () => props.query().length > 0;
  const hasMatches = () => hasQuery() && props.searchResult().count > 0;
  const hasNoMatches = () =>
    hasQuery() &&
    props.searchResult().count === 0 &&
    !props.searchResult().error;
  const regexError = () => props.searchResult().error ?? null;

  return (
    <View
      captureKeys={["escape", "enter", "shift+enter"]}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          props.onClose();
        } else if (e.key === "Enter" && hasQuery()) {
          if (e.modifiers.shift) props.onFindPrevious();
          else props.onFindNext();
        }
      }}
      style={{
        position: "absolute",
        top: 10,
        right: 14,
        ...enterMotion.style,
      }}
    >
      <Card
        variant="elevated"
        containerColor="surfaceContainerHigh"
        shape="large"
        elevation={3}
        class="border border-m3-outline-variant/60"
        style={{
          flexDirection: "column",
          paddingTop: 6,
          paddingBottom: 6,
          paddingLeft: 6,
          paddingRight: 8,
        }}
      >
      <Collapsible
        open={props.replaceOpen()}
        reveal
        revealSpring={M3_SPRING.fastEffects}
        content={
          <View
            style={{
              flexDirection: "row",
              alignItems: "center",
              gap: 6,
              paddingTop: 6,
              paddingLeft: 32,
            }}
          >
            <View
              class="bg-m3-surface-container-lowest border border-m3-outline-variant/70"
              style={{
                width: 224,
                height: 30,
                borderRadius: 10,
                paddingLeft: 10,
                paddingRight: 8,
                flexDirection: "row",
                alignItems: "center",
              }}
            >
              <Input
                value={props.replaceText()}
                placeholder={t("editor.replacePlaceholder")}
                submitBehavior="submit"
                class="text-m3-on-surface"
                onChange={({ value }) => props.onReplaceTextChange(value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    props.onClose();
                  } else if (e.key === "Enter" && hasMatches()) {
                    props.onReplace();
                  }
                }}
                onSubmit={() => {
                  if (hasMatches()) props.onReplace();
                }}
                style={{
                  flex: 1,
                  height: 24,
                  fontSize: 12.5,
                }}
              />
            </View>

            <Tooltip text={t("editor.replace")}>
              <IconButton
                accessibilityLabel={t("editor.replace")}
                variant="text"
                size={28}
                disabled={!hasMatches()}
                onPress={props.onReplace}
              >
                <Icon source={FIND_REPLACE} size={16} />
              </IconButton>
            </Tooltip>

            <Tooltip text={t("editor.replaceAll")}>
              <IconButton
                accessibilityLabel={t("editor.replaceAll")}
                variant="text"
                size={28}
                disabled={!hasMatches()}
                onPress={props.onReplaceAll}
              >
                <Icon source={SWAP_HORIZ} size={16} />
              </IconButton>
            </Tooltip>
          </View>
        }
      >
        {/* Row 1: Find input, inline match counter, flags, and navigation */}
        <View
          style={{
            flexDirection: "row",
            alignItems: "center",
            gap: 4,
          }}
        >
          <Tooltip text={t("editor.replace")}>
            <IconButton
              accessibilityLabel={t("editor.replace")}
              variant="text"
              size={28}
              onPress={props.onToggleReplace}
            >
              <Icon
                source={props.replaceOpen() ? EXPAND_MORE : CHEVRON_RIGHT}
                size={18}
              />
            </IconButton>
          </Tooltip>

          <View
            class={
              regexError() || hasNoMatches()
                ? "bg-m3-surface-container-lowest border border-m3-error"
                : "bg-m3-surface-container-lowest border border-m3-outline-variant/70"
            }
            style={{
              width: 224,
              height: 30,
              borderRadius: 10,
              paddingLeft: 10,
              paddingRight: 8,
              flexDirection: "row",
              alignItems: "center",
              gap: 6,
            }}
          >
            <Input
              value={props.query()}
              placeholder={t("editor.findPlaceholder")}
              autoFocus
              selectTextOnFocus
              submitBehavior="submit"
              class="text-m3-on-surface"
              onChange={({ value }) => props.onQueryChange(value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  props.onClose();
                } else if (e.key === "Enter" && hasQuery()) {
                  if (e.modifiers.shift) props.onFindPrevious();
                  else props.onFindNext();
                }
              }}
              onSubmit={() => {
                if (hasQuery()) props.onFindNext();
              }}
              style={{
                flex: 1,
                minWidth: 0,
                height: 24,
                fontSize: 12.5,
              }}
            />

            {() => {
              if (!hasQuery()) return null;
              const res = props.searchResult();
              const label = res.error
                ? "!"
                : res.count > 0 && res.current != null
                  ? `${res.current + 1}/${res.count}`
                  : t("editor.findNoResults");
              return (
                <Text
                  class={
                    res.error || res.count === 0
                      ? "text-m3-error"
                      : "text-m3-on-surface-variant"
                  }
                  style={{
                    fontSize: 11,
                    fontFamily: "monospace",
                    flexShrink: 0,
                  }}
                >
                  {label}
                </Text>
              );
            }}
          </View>

          <View style={{ flexDirection: "row", alignItems: "center", gap: 2 }}>
            <Tooltip text={t("editor.findMatchCase")}>
              <Button
                label="Aa"
                variant={props.caseSensitive() ? "tonal" : "text"}
                size={26}
                onPress={props.onToggleCaseSensitive}
              />
            </Tooltip>
            <Tooltip text={t("editor.findWholeWord")}>
              <Button
                label="ab"
                variant={props.wholeWord() ? "tonal" : "text"}
                size={26}
                onPress={props.onToggleWholeWord}
              />
            </Tooltip>
            <Tooltip text={t("editor.findRegex")}>
              <Button
                label=".*"
                variant={props.regex() ? "tonal" : "text"}
                size={26}
                onPress={props.onToggleRegex}
              />
            </Tooltip>
          </View>

          <View
            class="bg-m3-outline-variant/50"
            style={{ width: 1, height: 16, marginHorizontal: 2 }}
          />

          <Tooltip text={t("editor.findPrev")}>
            <IconButton
              accessibilityLabel={t("editor.findPrev")}
              variant="text"
              size={28}
              disabled={!hasMatches()}
              onPress={props.onFindPrevious}
            >
              <Icon source={EXPAND_LESS} size={18} />
            </IconButton>
          </Tooltip>

          <Tooltip text={t("editor.findNext")}>
            <IconButton
              accessibilityLabel={t("editor.findNext")}
              variant="text"
              size={28}
              disabled={!hasMatches()}
              onPress={props.onFindNext}
            >
              <Icon source={EXPAND_MORE} size={18} />
            </IconButton>
          </Tooltip>

          <Tooltip text={t("editor.findClose")}>
            <IconButton
              accessibilityLabel={t("editor.findClose")}
              variant="text"
              size={28}
              onPress={props.onClose}
            >
              <Icon source={CLOSE} size={16} />
            </IconButton>
          </Tooltip>
        </View>
      </Collapsible>

      {() => {
        const err = regexError();
        if (!err) return null;
        return (
          <Text
            class="text-m3-error"
            style={{
              fontSize: 11,
              paddingLeft: 34,
              paddingTop: 4,
              maxWidth: 360,
            }}
          >
            {err}
          </Text>
        );
      }}
      </Card>
    </View>
  );
}
