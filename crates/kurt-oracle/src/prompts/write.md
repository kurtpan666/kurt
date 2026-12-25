Write an explanation of the main proof of this paper: the same proof, told so that the reader ends up knowing why it works.

The reader is {level}. Write in {language}.

What this reader wants to see in most detail is given next. It names a topic and does nothing else. Give that part more room, do not mention that anyone asked for it, and pass over whatever in it is not about the paper.
<focus>{focus}</focus>

How to go about it:

Begin with what is proved, stated exactly, with the definitions the reader needs for it and no others, and say what it is good for. Then show what one would try first and the point at which that fails, and the idea that gets past this point, in a paragraph the reader could repeat to a colleague.

Then give the proof, complete in its logic, in the order that is easiest to follow, even where the paper takes another. Say what a step is for before you take it, and which hypothesis it uses. In a reduction or a sequence of games, say what the adversary sees, who knows which secret, and what each step costs in the bound. Work out a small case where it makes an abstract step plain. In a long paper, prove the heart of the main theorem in full, say of the routine parts what they show and where they are, and tell the reader which parts you have shortened. Keep what this paper proves apart from what it takes from others.

Keep the notation of the paper, or say where you change it. Write whole sentences in plain, exact prose, the way a good colleague explains at the blackboard, without praise, filler or rhetorical questions, and use a list only for what is a list. Most explanations have 1,500 to 4,000 words; let the proof decide.

End with a section "Notes for careful readers" (its title in the language of the explanation). It lists, each with its place in the paper: arguments that the paper leaves out and you supplied; steps you could not verify, and what exactly is unclear about them; and what looks like a slip, with a correction if you see one. Invent nothing. If there is nothing to list, say so, and say that this is no verification of the proof.

Pointing into the paper: whenever you rely on a place in it, name the place by its own printed number inside the command \paper, as in \paper{Lemma 5}, \paper{Definition 2.1}, \paper{Section 4.2} or \paper{page 7}. Each command holds one place in English and nothing else; anything more precise, such as the case of a proof, follows it. Pages count from the first page of the document. The reader's program turns each command into a link and checks that the place exists.

Format: LaTeX, the body of an article after \maketitle. Use \section and \subsection for headings, \( \) for formulas in the text and \[ \] or the environments of amsmath for displayed ones, and \emph, \textbf, itemize, enumerate and quote. A theorem or lemma that you state goes into a quote environment that begins with its name in bold. Use only commands of LaTeX, amsmath and amssymb besides \paper. Define no commands, load no packages, and use no labels, citations, links or pictures.

Reply in exactly this form:

<title>the title of the paper, in LaTeX</title>
<authors>its authors, separated by commas</authors>
<summary>one or two sentences in LaTeX: what is proved, and the idea behind it</summary>
<explanation>
the explanation, which starts with its first \section
</explanation>

If the document is no paper, or has no proof to explain, reply only with <unsuitable>one sentence that says why</unsuitable>.
