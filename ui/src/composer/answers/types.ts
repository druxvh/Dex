/** What kind of thing was worked out. It decides the picture and the words around the answer. */
export type AnswerKind = "sum" | "unit" | "date" | "time" | "colour" | "chance" | "code";

/** Another way to write an answer, ready to be copied. */
export type Detail = { label: string; value: string };

/** Something that can be worked out right here, without asking anyone. */
export type Answer = {
  kind: AnswerKind;
  /** What was understood, so that a misunderstanding shows. */
  asked: string;
  /** The answer as people read it. */
  value: string;
  /** The answer as other applications want it. */
  copy: string;
  /** A line below it. */
  note?: string;
  details?: Detail[];
  /** The colour itself, for CSS. */
  swatch?: string;
  /** Each try gives another one. */
  again?: boolean;
};

/** When and where somebody asks. */
export type Moment = {
  now: Date;
  /** How to write numbers and dates. Undefined is the way of the system. */
  locale: string | undefined;
  /** The time zone of the user, such as "Europe/Rome". */
  zone: string;
};
