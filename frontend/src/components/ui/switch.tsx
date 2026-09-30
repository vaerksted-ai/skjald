"use client"

import * as React from "react"
import * as SwitchPrimitives from "@radix-ui/react-switch"

import { cn } from "@/lib/utils"
import { useIsIOSPhone } from "@/hooks/usePlatform"

// iPhone gets the design's native-sized toggle (48x29, 24px knob) instead of the
// compact desktop one (h-5 w-9) - see the settings sub-page redesign in ios_design.
// `size="sm"` is the v4 small toggle (34x20, 16px knob, cyan when on) on every
// device, for inline switches such as Share's Names; its hit area is 44 px.
// `size="md"` is the settings-row toggle (44x26, 2px padding, 22px knob, #FF4FA3 track when on in both themes, white knob
// as in the v5 prototype) on every device; its hit area is 44 px too.
// `size="dialog"` is the v4 dialog toggle (40x24, 20px knob, cyan when on), for the
// switch inside the Correct a line dialog; 44 px hit area as well.
const Switch = React.forwardRef<
  React.ElementRef<typeof SwitchPrimitives.Root>,
  React.ComponentPropsWithoutRef<typeof SwitchPrimitives.Root> & { size?: "default" | "sm" | "md" | "dialog" }
>(({ className, size = "default", ...props }, ref) => {
  const isIOSPhone = useIsIOSPhone() && size === "default";
  const small = size === "sm";
  const medium = size === "md";
  const dialog = size === "dialog";

  return (
    <SwitchPrimitives.Root
      className={cn(
        dialog
          ? "peer relative inline-flex h-6 w-10 shrink-0 cursor-pointer items-center rounded-full border-2 border-transparent transition-colors after:absolute after:-inset-x-[5px] after:-inset-y-2.5 after:content-[''] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-accent data-[state=unchecked]:bg-hairline"
          : medium
          ? "peer relative inline-flex h-[26px] w-[44px] shrink-0 cursor-pointer items-center rounded-full border-2 border-transparent transition-colors after:absolute after:-inset-x-[5px] after:-inset-y-[10px] after:content-[''] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-[#FF4FA3] data-[state=unchecked]:bg-track"
          : small
          ? "peer relative inline-flex h-5 w-[34px] shrink-0 cursor-pointer items-center rounded-full border-2 border-transparent transition-colors after:absolute after:-inset-x-[5px] after:-inset-y-3 after:content-[''] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-accent data-[state=unchecked]:bg-hairline"
          : isIOSPhone
          ? "peer inline-flex h-[29px] w-12 shrink-0 cursor-pointer items-center rounded-full border-[2.5px] border-transparent shadow-sm transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-primary data-[state=unchecked]:bg-input"
          : "peer inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-full border-2 border-transparent shadow-sm transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-primary data-[state=unchecked]:bg-input",
        className
      )}
      {...props}
      ref={ref}
    >
      <SwitchPrimitives.Thumb
        className={cn(
          dialog
            ? "pointer-events-none block h-5 w-5 rounded-full bg-paper shadow-[0_1px_3px_rgba(0,0,0,0.2)] ring-0 transition-transform data-[state=checked]:translate-x-4 data-[state=unchecked]:translate-x-0"
            : medium
            ? "pointer-events-none block h-[22px] w-[22px] rounded-full bg-[#FFFFFF] shadow-[0_1px_3px_rgba(0,0,0,0.22)] ring-0 transition-transform data-[state=checked]:translate-x-[18px] data-[state=unchecked]:translate-x-0"
            : small
            ? "pointer-events-none block h-4 w-4 rounded-full bg-paper shadow-[0_1px_3px_rgba(0,0,0,0.2)] ring-0 transition-transform data-[state=checked]:translate-x-3.5 data-[state=unchecked]:translate-x-0"
            : isIOSPhone
            ? "pointer-events-none block h-6 w-6 rounded-full bg-paper shadow-[0_1px_3px_rgba(0,0,0,0.25)] ring-0 transition-transform data-[state=checked]:translate-x-[19px] data-[state=unchecked]:translate-x-0"
            : "pointer-events-none block h-4 w-4 rounded-full bg-background shadow-lg ring-0 transition-transform data-[state=checked]:translate-x-4 data-[state=unchecked]:translate-x-0"
        )}
      />
    </SwitchPrimitives.Root>
  );
})
Switch.displayName = SwitchPrimitives.Root.displayName

export { Switch }
