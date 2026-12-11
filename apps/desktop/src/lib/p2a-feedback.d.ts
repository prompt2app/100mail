// p2a-feedback.js 是从 prompt2app/feedback-sdk 同步来的 JS 文件，这里只声明本项目用到的部分。
export interface P2AFeedbackOpenOptions {
  app: string;
  version: string;
  lang?: string;
  theme?: "auto" | "light" | "dark";
  contact?: string;
  extra?: Record<string, unknown>;
  onSuccess?: (res: unknown) => void;
  onClose?: () => void;
}

declare const P2AFeedback: {
  open(options: P2AFeedbackOpenOptions): unknown;
};

export default P2AFeedback;
