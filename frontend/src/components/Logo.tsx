import Image from "next/image";
import { cn } from "@/lib/utils";

interface LogoProps {
    isCollapsed: boolean;
    className?: string;
}

function Logo({ isCollapsed, className }: LogoProps) {
  return isCollapsed ? (
    <div className={cn("flex items-center justify-start mb-2", className)}>
      <Image src="/logo-collapsed.png" alt="Skjald" width={32} height={32} />
    </div>
  ) : (
    <span className={cn("text-lg text-left font-semibold text-foreground mb-2 block", className)}>
      <span>Skjald</span>
    </span>
  );
}

export default Logo;
