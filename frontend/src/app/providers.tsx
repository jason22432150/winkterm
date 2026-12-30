"use client";

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useState, ReactNode } from "react";
import { I18nProvider } from "@/lib/i18n";
import { TerminalFontProvider } from "@/lib/terminalFontContext";
import { ThemeProvider } from "@/lib/theme";
import { VisualModeProvider } from "@/lib/visualMode";
import { ToastProvider } from "@/lib/toast";
import AuthGate from "@/components/AuthGate";

export function Providers({ children }: { children: ReactNode }) {
  const [queryClient] = useState(
    () =>
      new QueryClient({
        defaultOptions: {
          queries: {
            staleTime: 3000,
            retry: 2,
          },
        },
      })
  );

  return (
    <QueryClientProvider client={queryClient}>
      <ThemeProvider>
        <VisualModeProvider>
          <I18nProvider>
            <ToastProvider>
              <AuthGate><TerminalFontProvider>{children}</TerminalFontProvider></AuthGate>
            </ToastProvider>
          </I18nProvider>
        </VisualModeProvider>
      </ThemeProvider>
    </QueryClientProvider>
  );
}
