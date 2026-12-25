// components/AppMark.tsx
// Monograma neutro do app — substitui o antigo logo JGP na sidebar e nas janelas flutuantes.

import React from "react";
import clsx from "clsx";

interface AppMarkProps {
  /** Tamanho do badge em px (lado do quadrado). */
  size?: number;
  className?: string;
}

export const AppMark: React.FC<AppMarkProps> = ({ size = 30, className }) => (
  <div
    className={clsx(
      "flex-shrink-0 bg-primary-600 flex items-center justify-center text-white font-bold select-none pointer-events-none",
      className
    )}
    style={{ width: size, height: size, fontSize: Math.round(size * 0.45) }}
  >
    M
  </div>
);
