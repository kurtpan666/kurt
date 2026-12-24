#!/usr/bin/env python3
"""Stands in the place of Anthropic's API while the application is tested.

It answers what Kurt asks when it has the main proof of the example paper
explained: how long the paper is, an explanation, and corrections to it. The
texts were written for this test; two errors are in the explanation so that
there is something to correct. Prints what it was asked for.

    claude-standin.py PORT [SECONDS]    (how long each answer takes)
"""

import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(sys.argv[1])
SECONDS = float(sys.argv[2]) if len(sys.argv) > 2 else 0.0

DRAFT = r"""<title>Commitments from Pseudorandomness, and a Suspicious Encryption Scheme</title>
<authors>Ada Example, Bertrand Placeholder</authors>
<summary>Naor's commitment binds even an unbounded sender, because a random string of the receiver rules out a second opening, and it hides the bit from every efficient receiver, because a pseudorandom string looks the same whether or not that string is added to it.</summary>
<explanation>
\section{What is proved}

A commitment scheme is a sealed envelope made of bits. In the first phase the sender puts a bit \(b\) into it, in the second the envelope is opened. \emph{Hiding} says that the receiver learns nothing about \(b\) in between; \emph{binding} says that the sender cannot open the same envelope to both bits. \paper{Definition 2.3} calls a scheme \emph{statistically} binding if this holds even for a sender with unlimited computing power.

The construction uses one tool, a pseudorandom generator \(\mathsf{G}\colon \{0,1\}^n \to \{0,1\}^{3n}\): a function that stretches a short random seed into a string three times as long, which no efficient test can tell from a random string of that length (\paper{Definition 2.2}). With it, \paper{Construction 3.1} commits to \(b\) as follows. The receiver sends a random string \(r \in \{0,1\}^{3n}\). The sender picks a seed \(s \in \{0,1\}^n\) and answers with
\[
  c \;=\; \mathsf{G}(s) \oplus b \cdot r ,
\]
that is, with \(\mathsf{G}(s)\) for the bit \(0\) and with \(\mathsf{G}(s) \oplus r\) for the bit \(1\). To open the commitment it reveals \(b\) and \(s\).

\begin{quote}
\textbf{\paper{Theorem 3.2}.} Except with probability at most \(2^{-n}\) over the choice of \(r\), no commitment can be opened to both bits. And for every efficient receiver \(\mathcal{A}\) there are efficient distinguishers \(\mathcal{D}_1, \mathcal{D}_2\) with
\[
  \mathsf{Adv}^{\mathrm{hide}}(\mathcal{A}) \;\le\; \mathsf{Adv}^{\mathrm{prg}}_{\mathsf{G}}(\mathcal{D}_1) + \mathsf{Adv}^{\mathrm{prg}}_{\mathsf{G}}(\mathcal{D}_2).
\]
\end{quote}

\section{What one would try first}

It is tempting to commit without any message of the receiver: send \(\mathsf{G}(s)\) for \(0\) and the complement of \(\mathsf{G}(s)\) for \(1\). This hides the bit as well as the scheme above. But nothing keeps a generator from having two seeds with complementary outputs, and a sender who knows such a pair opens the envelope either way. Pseudorandomness is a promise about what \emph{typical} outputs look like to an efficient observer. It says nothing about rare pairs of seeds that a powerful sender can search for.

The idea that gets past this is to let the receiver choose the shift \(r\) after the generator is fixed. A pair of seeds is dangerous for one value of \(r\) only, and there are far fewer pairs of seeds than there are strings of length \(3n\).

\section{Binding: counting pairs of seeds}

Suppose that a commitment \(c\) can be opened to both bits. Then there are seeds \(s_0\) and \(s_1\) with \(c = \mathsf{G}(s_0)\) and \(c = \mathsf{G}(s_1) \oplus r\), and therefore
\[
  \mathsf{G}(s_0) \oplus \mathsf{G}(s_1) \;=\; r .
\]
The left side depends on the pair \((s_0, s_1)\) alone, and there are \(2^{n}\) such pairs. Each of them rules out one string \(r\). The receiver picks \(r\) uniformly among \(2^{3n}\) strings, so by the union bound it hits one of the dangerous ones with probability at most \(2^{2n}/2^{3n} = 2^{-n}\).

This is where the length \(3n\) comes from: twice \(n\) pays for the pairs of seeds, and the last \(n\) bits are the security that remains. The argument never asks how the sender computes, which is why it holds against unbounded senders.

\section{Hiding: two steps through randomness}

Now the receiver is the adversary, and it is efficient. It chose \(r\), perhaps not at random, and sees \(c\). To show that a commitment to \(0\) looks like a commitment to \(1\), the proof walks from one to the other in four games.

\begin{enumerate}
\item In Game 0 the receiver gets \(\mathsf{G}(s)\), a commitment to \(0\).
\item In Game 1 it gets a uniformly random string \(u\) instead. A receiver that behaves differently in Games 0 and 1 tells the output of \(\mathsf{G}\) from a random string: this is \(\mathcal{D}_1\), and the step costs its advantage.
\item In Game 2 it gets \(u \oplus r\). For any fixed \(r\) this is again a uniformly random string, so nothing changes, and the step costs nothing.
\item In Game 3 it gets \(\mathsf{G}(s) \oplus r\), a commitment to \(1\). The step is the first one backwards, with \(r\) added at the end, and costs the advantage of \(\mathcal{D}_2\).
\end{enumerate}

Adding up the three steps gives the bound of the theorem. The middle step is the heart of the matter: a random string hides whether something was added to it. That is the one-time pad, and the two outer steps say that an efficient receiver cannot notice when the pad is only pseudorandom.

\section{Notes for careful readers}

\begin{itemize}
\item The proof of \paper{Theorem 3.2} takes \(r\) as given in the hiding part, and does not say that the receiver may choose it dishonestly. The argument covers this case, because \(u \oplus r\) is uniform for every \(r\) that does not depend on \(u\).
\item For the step from Game 0 to Game 1 the paper points to \paper{Lemma 2.5}. This is not needed: \paper{Construction 3.1} starts from a generator, and the step uses only \paper{Definition 2.2}.
\item The paper never defines the advantage \(\mathsf{Adv}^{\mathrm{hide}}\). The explanation takes it to be the difference between the probabilities that the receiver answers \(1\) in Games 0 and 3.
\end{itemize}

This is an explanation, and no verification of the proof.
</explanation>"""

REVIEW = r"""<edit>
<find>and there are \(2^{n}\) such pairs</find>
<replace>and there are \(2^{2n}\) such pairs</replace>
</edit>

<edit>
<find>the paper points to \paper{Lemma 2.5}</find>
<replace>the paper points to \paper{Lemma 2.4}</replace>
</edit>

<reviewed/>"""

PROPOSALS = {
    "proposals": [
        {"query": "implies(owf, signature)", "hypotheses": [], "rationale": "Whether signatures need more than a one-way function."},
        {"query": "implies(owf, pke)", "hypotheses": [], "rationale": "The same for public-key encryption."},
    ],
    "missing_concepts": [],
}


def tokens(content):
    """About as many as the real one would count."""
    texts = [content] if isinstance(content, str) else [b.get("text", "") + b.get("source", {}).get("data", "")[:40000] for b in content]
    return 1000 + sum(map(len, texts)) // 4


class Api(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def reply(self, value):
        body = json.dumps(value).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        print("GET", self.path, flush=True)
        self.reply({
            "type": "model", "id": self.path.rsplit("/", 1)[-1], "display_name": "Stand-in",
            "created_at": "2026-12-01T00:00:00Z", "deprecated_at": None, "retires_at": None, "lifecycle": "active",
            "line": "opus", "max_input_tokens": 1000000, "max_tokens": 128000, "capabilities": None,
        })

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["content-length"])))
        content = body["messages"][0]["content"]
        kinds = "text" if isinstance(content, str) else ", ".join(block["type"] for block in content)
        print("POST", self.path, body.get("model"), kinds, flush=True)
        if self.path.startswith("/v1/messages/count_tokens"):
            return self.reply({"input_tokens": tokens(content), "context_management": None})
        usage = {"input_tokens": tokens(content), "output_tokens": 1}
        message = {
            "id": "msg_standin", "type": "message", "role": "assistant", "model": body["model"], "content": [],
            "stop_reason": None, "stop_sequence": None, "stop_details": None, "usage": usage,
        }
        if not body.get("stream"):
            message["content"] = [{"type": "text", "text": json.dumps(PROPOSALS)}]
            message["stop_reason"] = "end_turn"
            return self.reply(message)
        second = "Someone else wrote the explanation below" in json.dumps(content)
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("connection", "close")
        self.end_headers()
        self.stream(message, REVIEW if second else DRAFT, 3100 if second else 9400)
        self.close_connection = True

    def stream(self, message, text, tokens):
        def event(kind, **more):
            self.wfile.write(f"event: {kind}\ndata: {json.dumps({'type': kind, **more})}\n\n".encode())
            self.wfile.flush()

        try:
            event("message_start", message=message)
            event("content_block_start", index=0, content_block={"type": "text", "text": ""})
            time.sleep(SECONDS / 4)
            parts = [text[i:i + 60] for i in range(0, len(text), 60)]
            for part in parts:
                event("content_block_delta", index=0, delta={"type": "text_delta", "text": part})
                time.sleep(SECONDS / len(parts))
            event("content_block_stop", index=0)
            event("message_delta", delta={"stop_reason": "end_turn", "stop_sequence": None}, usage={"output_tokens": tokens})
            event("message_stop")
        except BrokenPipeError:
            print("stopped by the other side", flush=True)


ThreadingHTTPServer(("127.0.0.1", PORT), Api).serve_forever()
