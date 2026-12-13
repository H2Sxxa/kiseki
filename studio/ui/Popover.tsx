import { Popover as BasePopover } from "nsh/base";
import type { Align, JSX, Placement } from "nsh";
import { STUDIO_RADIUS, studioTokens } from "./theme";

export interface StudioPopoverProps {
  open?: boolean;
  placement?: Placement;
  align?: Align;
  offset?: number;
  width?: number;
  trigger: JSX.Element;
  children?: JSX.Element;
  onOpenChange?: (open: boolean) => void;
}

/** Styled floating tonal popover wrapping `nsh/base` `Popover`. */
export function StudioPopover(props: StudioPopoverProps) {
  return (
    <BasePopover
      open={props.open}
      placement={props.placement ?? "right"}
      align={props.align ?? "end"}
      offset={props.offset ?? 10}
      closeOnEscape
      closeOnPressOutside
      onOpenChange={({ open }) => props.onOpenChange?.(open)}
      trigger={props.trigger}
      popupClass="shadow-xl"
      popupStyle={{
        width: props.width ?? 284,
        backgroundColor: studioTokens().surface.base,
        borderRadius: STUDIO_RADIUS.lg,
        padding: 14,
        gap: 12,
      }}
    >
      {props.children}
    </BasePopover>
  );
}
