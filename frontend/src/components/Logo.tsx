import React from "react";
import Image from "next/image";
import { Dialog, DialogContent, DialogTitle, DialogTrigger } from "./ui/dialog";
import { VisuallyHidden } from "./ui/visually-hidden";
import { About } from "./About";
import { cn } from "@/lib/utils";

interface LogoProps {
    isCollapsed: boolean;
    className?: string;
}

const Logo = React.forwardRef<HTMLButtonElement, LogoProps>(({ isCollapsed, className }, ref) => {
  return (
    <Dialog aria-describedby={undefined}>
      {isCollapsed ? (
        <DialogTrigger asChild>
          <button ref={ref} className={cn("flex items-center justify-start mb-2 cursor-pointer bg-transparent border-none p-0 hover:opacity-80 transition-opacity", className)}>
            <Image src="/logo-collapsed.png" alt="Logo" width={40} height={32} />
          </button>
        </DialogTrigger>
      ) : (
        <DialogTrigger asChild>
          <span className={cn("text-lg text-left font-semibold text-foreground mb-2 block cursor-pointer hover:opacity-80 transition-opacity", className)}>
            <span>Skjald</span>
          </span>
        </DialogTrigger>
      )}
      <DialogContent>
        <VisuallyHidden>
          <DialogTitle>About Skjald</DialogTitle>
        </VisuallyHidden>
        <About />
      </DialogContent>
    </Dialog>
  );
});

Logo.displayName = "Logo";

export default Logo;