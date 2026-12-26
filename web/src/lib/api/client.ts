/**
 * The typed client: one method per route of the HTTP API (docs/architecture.md), plus the live event stream. The
 * real implementation talks to `cram` over `/api`; in development `?fixture=1` (or `VITE_FIXTURE=1`) swaps in the
 * in-memory demo course from fixture.ts behind the same interface. Every non-2xx response becomes a thrown `Error`
 * carrying the server's `ApiError.message`.
 */
import type {
	Account,
	AddFriend,
	AgentInfo,
	AiAccount,
	Answer,
	AuthStart,
	AnswerInput,
	AnswerReflection,
	ApiError,
	BranchChat,
	CheckedLink,
	BuildRequest,
	Card,
	CardDraft,
	CardInput,
	CardPatch,
	CardRewriteRequest,
	Chat,
	ChatImage,
	ChatMessage,
	ChatPatch,
	CheckRequest,
	CheckResult,
	Course,
	CourseGraph,
	CoursePatch,
	CramSheet,
	DuelAnswer,
	Event,
	Folder,
	FolderAdd,
	FolderPatch,
	GradeInput,
	GradeResult,
	HearRequest,
	Heard,
	ImportPreview,
	InboxItem,
	ImportChoice,
	ProbeBank,
	Invite,
	Insights,
	LevelMove,
	LikeThis,
	MadeQuestion,
	Question,
	QuestionFlag,
	UnitLevel,
	LearningCatalog,
	LearningPatch,
	LearningProfile,
	RecipeSuggestion,
	SuggestionAnswer,
	LessonProgress,
	LessonResponse,
	Friends,
	HostRoom,
	JoinRoom,
	LocalProfile,
	Me,
	MePatch,
	MergeReport,
	NewChat,
	NewCourse,
	NewFolder,
	NewQuickCram,
	NewLink,
	Plan,
	Prereq,
	PrimingAnswer,
	PrimingNext,
	StrugglingWith,
	PrimingResult,
	PrimingSession,
	PriorPatch,
	ProfileOffer,
	Profile,
	ProgressLine,
	PublishResult,
	Quiz,
	QuickCram,
	QuizConfig,
	ReviewQuery,
	ReviewQueue,
	RoomAddress,
	RoomProgress,
	RoomSay,
	RoomTimerChange,
	SchedulerInfo,
	SendMessage,
	SendCourse,
	SentCourse,
	SelfRating,
	SignInStatus,
	ShareOptions,
	Source,
	SourceKind,
	StartDuel,
	StartPriming,
	Unit,
	UnitInput,
	UnitPatch,
	TtsRequest,
	Transcriber,
	Transcript,
	SourcePatch,
	UnitStruggling,
	UnitNotes,
	SourcePage,
	ExplainInput,
	ExplainResult,
	NotesStudy,
	MarkPart,
	NewHighlight,
	NotesHighlight,
	UnitPath,
	UpdateCheck,
	CourseVoice,
	VoicePatch,
	TogetherState,
	WidgetReply
} from './bindings.ts';

export type StreamState = 'connecting' | 'open' | 'retrying';

export type Upload = { file: File; kind: SourceKind };

/** A file the server sent as an attachment, with the name it chose. */
export type Download = { blob: Blob; filename: string };

export interface Api {
	agent(): Promise<AgentInfo>;
	/** Tries an API key with its company, keeps it and turns the agents on; throws with why it can't, in plain words. */
	useKey(key: string): Promise<AgentInfo>;
	/** Opens a subscription's sign-in in a window (`agentChanged` when it closes); throws where none can open. */
	signInAgent(account: AiAccount): Promise<void>;
	/** Looks for the agents again, once that sign-in was done in a terminal. */
	signedInAgent(account: AiAccount): Promise<AgentInfo>;
	courses(): Promise<Course[]>;
	createCourse(body: NewCourse): Promise<Course>;
	patchCourse(id: string, body: CoursePatch): Promise<Course>;
	deleteCourse(id: string): Promise<void>;
	/** Home's folders, oldest first (`foldersChanged` says when to ask again). */
	folders(): Promise<Folder[]>;
	/** A folder of these courses, empty name for "Folder"; a course that was in another folder leaves it. */
	createFolder(body: NewFolder): Promise<Folder>;
	renameFolder(id: string, body: FolderPatch): Promise<Folder>;
	/** Puts a course in the folder, out of the one it was in. */
	addToFolder(id: string, body: FolderAdd): Promise<Folder>;
	/** Takes a course out; the folder goes with its last. */
	removeFromFolder(id: string, courseId: string): Promise<void>;
	/** Removes the folder only: its courses go back on Home. */
	deleteFolder(id: string): Promise<void>;
	/**
	 * A quick cram in one go: a light course with one unit (the topic), the links and files as its sources and the
	 * Tutor chat on the unit. Every link is checked first; when anything fails nothing is left behind.
	 */
	createQuick(body: NewQuickCram, files: File[]): Promise<QuickCram>;
	graph(courseId: string): Promise<CourseGraph>;
	uploadSources(courseId: string, files: Upload[]): Promise<Source[]>;
	/** Adds a web page or video as a Link source. */
	addLink(courseId: string, body: NewLink): Promise<Source>;
	/** The link check every source gets, asked before a course exists; throws with what's wrong. */
	checkLink(body: NewLink): Promise<CheckedLink>;
	sourceUrl(id: string): string;
	/** A small picture of a PDF source's first page; null where there are none (the demo). */
	sourceThumbUrl(id: string): string | null;
	deleteSource(id: string): Promise<void>;
	/** Lets agents open a link that came in an imported course. */
	acceptSource(id: string): Promise<Source>;
	/** Flags a source as a priority, comments on it or changes its kind; agents see all three. A field left out stays. */
	patchSource(id: string, patch: SourcePatch): Promise<Source>;
	/** Starts the map builder; `choices` are New course's videos and card kinds. */
	build(courseId: string, instructions: string, choices?: Omit<BuildRequest, 'instructions'>): Promise<Chat>;
	/** What omp hears in a learner's words about a new course (503 when it can't: New course goes on without). */
	hear(body: HearRequest): Promise<Heard>;
	/** The Cat tutor's words as a WAV in Piper's voice (503 without Piper or a voice: the cat uses the browser's). */
	tts(body: TtsRequest): Promise<Blob>;
	/** Whether this computer can turn recorded speech into words (whisper.cpp), with the model download's progress. */
	transcriber(): Promise<Transcriber>;
	/** Starts fetching the speech model once; the state after. */
	fetchTranscriber(): Promise<Transcriber>;
	/** A take of recorded speech as words, heard by whisper.cpp on the server (503 with how to install it when missing). */
	transcribe(audio: Blob): Promise<Transcript>;
	createUnit(courseId: string, body: UnitInput): Promise<Unit>;
	patchUnit(id: string, body: UnitPatch): Promise<Unit>;
	deleteUnit(id: string): Promise<void>;
	startUnit(id: string): Promise<Unit>;
	addPrereq(body: Prereq): Promise<void>;
	removePrereq(body: Prereq): Promise<void>;
	cards(courseId: string, unitId?: string): Promise<Card[]>;
	createCard(body: CardInput): Promise<Card>;
	patchCard(id: string, body: CardPatch): Promise<Card>;
	/** The card as omp would change it, as `body.ask` says; not saved (`patchCard` applies it). 503 when omp is off. */
	rewriteCard(id: string, body: CardRewriteRequest): Promise<CardDraft>;
	deleteCard(id: string): Promise<void>;
	reviewQueue(body: ReviewQuery): Promise<ReviewQueue>;
	grade(body: GradeInput): Promise<GradeResult>;
	check(body: CheckRequest): Promise<CheckResult>;
	quizzes(courseId: string): Promise<Quiz[]>;
	createQuiz(courseId: string, body: QuizConfig): Promise<Quiz>;
	quiz(id: string): Promise<Quiz>;
	/** What the agent writing a quiz has done so far (its last 50 lines; empty once the quiz is written). */
	quizProgress(id: string): Promise<ProgressLine[]>;
	/** Stops the writer of a quiz being written: the quiz fails as stopped (a written one comes back as it is). */
	stopQuiz(id: string): Promise<Quiz>;
	startQuiz(id: string): Promise<Quiz>;
	answer(quizId: string, body: AnswerInput): Promise<Answer>;
	/** A comment the learner adds on the feedback after an answer (how sure comes with the answer itself). */
	reflectAnswer(quizId: string, body: AnswerReflection): Promise<Answer>;
	finishQuiz(id: string): Promise<Quiz>;
	/** Every unit's level and what its next step needs (docs/levels.md). */
	levels(courseId: string): Promise<UnitLevel[]>;
	/** Move up anyway, Stay here, or let CRAM move it again. */
	moveLevel(unitId: string, body: LevelMove): Promise<UnitLevel>;
	/** Fix: a quiz of the unit's ready twins (409 when none is ready). */
	fixLevel(unitId: string): Promise<Quiz>;
	/** "Quiz me": a short quiz written at the unit's next step. */
	quizAtLevel(unitId: string): Promise<Quiz>;
	/** Which of a quiz's questions CRAM made, at which step. */
	madeQuestions(quizId: string): Promise<MadeQuestion[]>;
	/** "New one like this" on a quiz question: resolves with it once made, checked and put right after it (progress as `quizProgress`). */
	likeQuestion(quizId: string, questionId: string, body: LikeThis): Promise<Question>;
	/** "New one like this" on a chat question card: resolves with the new card's message once it is asked. */
	likeWidget(widgetId: string, body: LikeThis): Promise<ChatMessage>;
	/** Flags a question of a quiz being taken as wrong or unclear, or takes the flag off: it doesn't count. */
	flagQuestion(quizId: string, questionId: string, body: QuestionFlag): Promise<Quiz>;
	/** Flags an answered chat question card as wrong or unclear, or takes the flag off. */
	flagWidget(widgetId: string, body: QuestionFlag): Promise<ChatMessage>;
	deleteQuiz(id: string): Promise<void>;
	plan(courseId: string): Promise<Plan>;
	insights(courseId: string): Promise<Insights>;
	chats(courseId: string): Promise<Chat[]>;
	/** Where each chat's lesson plan stands, for the Tutor page. */
	lessons(courseId: string): Promise<LessonProgress[]>;
	/** `pictures`: of its first message. */
	createChat(body: NewChat, pictures?: Blob[]): Promise<Chat>;
	patchChat(id: string, body: ChatPatch): Promise<Chat>;
	/** Deletes the chat with every branch under it; their agents stop. */
	deleteChat(id: string): Promise<void>;
	messages(chatId: string): Promise<ChatMessage[]>;
	/** Sends a message with any pictures (prepared by `#lib/pictures.ts`; at most six). */
	send(chatId: string, body: SendMessage, pictures?: Blob[]): Promise<void>;
	/** "Just tell me": sends that as the learner and, for this turn only, has the tutor explain directly, then ask one check. */
	justTellMe(chatId: string): Promise<void>;
	/** Where a chat message's picture is served. */
	chatImageUrl(chatId: string, image: ChatImage): string;
	stop(chatId: string): Promise<void>;
	branch(chatId: string, body: BranchChat): Promise<Chat>;
	/** Answers an agent's question, with how sure (set before the reveal): graded on the card at once. */
	replyWidget(widgetId: string, body: WidgetReply): Promise<void>;
	/** A quiz finished since the tutor chat last moved: CRAM tells the tutor to go over it, in its own voice. */
	goOverQuiz(chatId: string, quizId: string): Promise<void>;
	/** Answers a lesson step's controls (`teach_step`). */
	replyLesson(lessonId: string, body: LessonResponse): Promise<void>;
	/** The course as a `.cram` file (sharing: see docs/sharing.md). */
	exportCourse(courseId: string, body: ShareOptions): Promise<Download>;
	/** Creates the share link the first time, else publishes a new revision. */
	publish(courseId: string, body: ShareOptions): Promise<PublishResult>;
	unpublish(courseId: string): Promise<void>;
	/** The course's Find what you know questions as "Works without AI" would bake them into a share. */
	probeBank(courseId: string): Promise<ProbeBank>;
	/** Has an agent write Find what you know questions for the units without any (`writing` until they land). */
	makeProbes(courseId: string): Promise<ProbeBank>;
	/** Whether the origin share has a newer revision; a check from the last few hours answers unless `force`. */
	checkUpdate(courseId: string, force?: boolean): Promise<UpdateCheck>;
	applyUpdate(courseId: string): Promise<MergeReport>;
	/** What a `.cram` file, or a share link (page URL, bare id or direct `.cram` URL), contains. */
	importPreview(from: File | string): Promise<ImportPreview>;
	/** Imports a previewed bundle: a new course, or the existing copy updated. `acceptLinks` lets agents open its links. */
	importCourse(token: string, choice?: ImportChoice): Promise<Course>;
	/** "Find what you know" (docs/priming.md): starts a session, Preparing while its questions are written. */
	startPriming(courseId: string, body: StartPriming): Promise<PrimingSession>;
	/** The course's open session, for resuming after a reload; `null` when there is none. */
	openPriming(courseId: string): Promise<PrimingSession | null>;
	primingSession(id: string): Promise<PrimingSession>;
	/** Grades an answer given with how sure (set before the reveal) and shows it back (`feedback`); it counts after `nextPriming`. */
	answerPriming(id: string, body: PrimingAnswer): Promise<PrimingSession>;
	/** Goes on from the feedback, with an optional note on what they knew: the answer counts and the next question comes. */
	nextPriming(id: string, body: PrimingNext): Promise<PrimingSession>;
	/** "I'm struggling with this" on a question, or taking it back: its unit moves up the plan and the tutor starts there. */
	strugglingPriming(id: string, body: StrugglingWith): Promise<PrimingSession>;
	/** Flags the question on screen as wrong or unclear (never asked again; its unit is written again), or takes the flag off. */
	flagPriming(id: string, questionId: string, body: QuestionFlag): Promise<PrimingSession>;
	/** Self-sort, or correcting a unit's level before finishing. */
	ratePriming(id: string, body: SelfRating): Promise<PrimingSession>;
	/** Applies the priors, seeds Known cards and writes the Prove it quiz. */
	finishPriming(id: string): Promise<PrimingResult>;
	abandonPriming(id: string): Promise<void>;
	/** "Skip, teach me everything". */
	skipPriming(courseId: string): Promise<Course>;
	/** Changes (or clears, with `level: null`) what the learner already knew of one unit. */
	patchPrior(unitId: string, body: PriorPatch): Promise<Unit>;
	/** The cram sheet (assembled from card backs until an agent has written it). */
	sheet(courseId: string): Promise<CramSheet>;
	/** Rewrites the cram sheet; `updating` until it lands (SheetChanged). */
	regenerateSheet(courseId: string): Promise<CramSheet>;
	/** "I'm struggling with this" on a whole unit, or taking it back (which also clears its questions' marks). */
	setStruggling(unitId: string, body: UnitStruggling): Promise<Unit>;
	/** A unit's notes: their status, the Detailed and Summary text, the checker's report, the writer's progress. */
	unitNotes(unitId: string): Promise<UnitNotes>;
	/** Writes (or rewrites) a unit's notes; Writing until they land (NotesChanged). */
	writeNotes(unitId: string): Promise<UnitNotes>;
	/** Checks an explain-it-back answer in a unit's notes: which of its key points it covers. */
	explainBack(unitId: string, body: ExplainInput): Promise<ExplainResult>;
	/** One PDF page's text, as CRAM extracted it (page peek). */
	sourcePage(sourceId: string, page: number): Promise<SourcePage>;
	/** A unit's Got it / Shaky marks and highlights. */
	notesStudy(unitId: string): Promise<NotesStudy>;
	/** Got it / Shaky on a part (or `mark: null` to take it off); the plan follows (PlanChanged). */
	markPart(unitId: string, body: MarkPart): Promise<NotesStudy>;
	addHighlight(unitId: string, body: NewHighlight): Promise<NotesHighlight>;
	removeHighlight(unitId: string, highlightId: string): Promise<NotesStudy>;
	/** The quizzes the four-step path through a unit stands on. */
	unitPath(unitId: string): Promise<UnitPath>;
	/** The course's voice card: the book it comes from, its status, the card, where it is followed. */
	voice(courseId: string): Promise<CourseVoice>;
	/** Turns Voice on from a PDF book (replacing another book's card), or rewrites its card; Writing until it lands (VoiceChanged). */
	writeVoice(courseId: string, sourceId: string): Promise<CourseVoice>;
	/** Edits the card or flips a switch; a field left out stays as it was. */
	patchVoice(courseId: string, patch: VoicePatch): Promise<CourseVoice>;
	/** Turns Voice off; the card goes. */
	voiceOff(courseId: string): Promise<CourseVoice>;
	/** The scheduler every course shares: FSRS-7 with the default or the fitted weights, and reviews toward a fit. */
	scheduler(): Promise<SchedulerInfo>;
	/** Fits the scheduler to the reviews so far; resolves once it is done and the cards are rescheduled. */
	fitScheduler(): Promise<SchedulerInfo>;
	/** Signed in or not, with the account (`GET /api/account`). */
	account(): Promise<Account>;
	/** Starts a device sign-in: a code to type on the sign-in page, on any device. Then poll `signInStatus`. */
	startSignIn(): Promise<AuthStart>;
	/** Where the sign-in started here stands (`done` once the session arrived). */
	signInStatus(): Promise<SignInStatus>;
	cancelSignIn(): Promise<void>;
	signOut(): Promise<void>;
	/** Removes the online account and everything on the service; this computer keeps its courses. */
	deleteAccount(): Promise<void>;
	/** The first sign-in's question: put the profile made here on the online profile, or not. */
	answerProfileOffer(body: ProfileOffer): Promise<Account>;
	/** "Remove from profile": a course here goes to Only me (failing closed); one from elsewhere is taken off. */
	removeFromProfile(shareId: string): Promise<void>;
	/** "Use without an account": remembered on this computer. */
	skipAccount(): Promise<void>;
	/** The profile kept on this computer (`null` until one is made); works without an online account. */
	localProfile(): Promise<LocalProfile | null>;
	putLocalProfile(body: LocalProfile): Promise<LocalProfile>;
	/** The recipes, chat styles and comfort settings (the one copy). */
	learningCatalog(): Promise<LearningCatalog>;
	/** How the learner learns; `null` until they pick a recipe. */
	learning(): Promise<LearningProfile | null>;
	/** Any part of the profile; the first patch makes it. A new recipe brings its own tweaks. */
	patchLearning(body: LearningPatch): Promise<LearningProfile>;
	/** The one recipe switch CRAM suggests now, with why; `null` when nothing holds. */
	learningSuggestion(): Promise<RecipeSuggestion | null>;
	/** Switch to the suggested recipe, or Keep (that suggestion stays quiet for two weeks). */
	answerSuggestion(body: SuggestionAnswer): Promise<LearningProfile>;
	/**
	 * Uploads the profile photo (PNG, JPEG or WebP, at most 5 MB) in place of the last one; `onProgress` hears the
	 * share sent so far (0–1). Signed in without a profile on this computer, one is made from the online account.
	 */
	putLocalPhoto(photo: Blob, onProgress?: (sent: number) => void): Promise<LocalProfile>;
	/** Takes the photo away; the face goes back to initials. */
	deleteLocalPhoto(): Promise<LocalProfile | null>;
	patchMe(body: MePatch): Promise<Me>;
	/** Someone's profile, courses filtered to what the viewer may see. */
	user(id: string): Promise<Profile>;
	friends(): Promise<Friends>;
	/** Asks by email; answered the same whether or not anyone has that address. */
	addFriend(body: AddFriend): Promise<Friends>;
	acceptFriend(requestId: string): Promise<Friends>;
	declineFriend(requestId: string): Promise<Friends>;
	removeFriend(userId: string): Promise<Friends>;
	/** A one-use code (and page) that makes whoever uses it your friend, within a week. */
	createInvite(): Promise<Invite>;
	redeemInvite(code: string): Promise<Friends>;
	cancelInvite(id: string): Promise<Friends>;
	block(userId: string): Promise<Friends>;
	unblock(userId: string): Promise<Friends>;
	/** Courses friends sent. */
	inbox(): Promise<InboxItem[]>;
	/** Previews a sent course; the preview's token works with `importCourse`. */
	openInbox(id: string): Promise<ImportPreview>;
	dismissInbox(id: string): Promise<void>;
	/** Publishes the course when needed, then sends it to each friend. */
	sendCourse(courseId: string, body: SendCourse): Promise<SentCourse>;
	/** This computer's part in a study room: none, hosting one, or in a friend's (live: `togetherChanged`). */
	together(): Promise<TogetherState>;
	/** The addresses a room could listen on: Tailscale first, then the local network. */
	roomAddresses(): Promise<RoomAddress[]>;
	/** Opens a room on the course: a second listener on the chosen addresses, serving only the room. */
	hostRoom(body: HostRoom): Promise<TogetherState>;
	/** Joins a friend's room from their invite (`cram-room://…`, or the address and the code). */
	joinRoom(body: JoinRoom): Promise<TogetherState>;
	/** The host ends the room; a guest leaves it. */
	leaveRoom(): Promise<TogetherState>;
	/** How far this member is in their own review. */
	roomProgress(body: RoomProgress): Promise<void>;
	roomSay(body: RoomSay): Promise<void>;
	/** The host starts, pauses or restarts the shared timer. */
	roomTimer(body: RoomTimerChange): Promise<TogetherState>;
	/** The host starts a duel: five questions from a quiz, or from their cards. */
	startDuel(body: StartDuel): Promise<TogetherState>;
	rematch(): Promise<TogetherState>;
	duelAnswer(body: DuelAnswer): Promise<void>;
	/** Opens the live stream; returns a function that closes it. */
	subscribe(onEvent: (e: Event) => void, onState: (s: StreamState) => void): () => void;
}

const BASE = '/api';

/** Sends a request; a non-2xx response or no connection becomes an `Error` with the server's words. */
async function request(method: string, path: string, body?: unknown): Promise<Response> {
	let res: Response;
	try {
		res = await fetch(BASE + path, {
			method,
			headers: body === undefined || body instanceof FormData ? undefined : { 'content-type': 'application/json' },
			body: body === undefined ? undefined : body instanceof FormData ? body : JSON.stringify(body)
		});
	} catch {
		throw new Error('Can’t reach CRAM. Is `cram` still running?');
	}
	if (!res.ok) {
		let message = `${res.status} ${res.statusText}`.trim();
		try {
			const err = (await res.json()) as ApiError;
			if (err && typeof err.message === 'string' && err.message) message = err.message;
		} catch {
			// not JSON: keep the status line
		}
		throw new Error(message);
	}
	return res;
}

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
	const res = await request(method, path, body);
	if (res.status === 204 || res.status === 202) return undefined as T;
	const text = await res.text();
	return (text ? JSON.parse(text) : undefined) as T;
}

/** Sends a file as the raw body with upload progress (fetch can't report it); errors read as in `request`. */
function upload<T>(method: string, path: string, file: Blob, onProgress?: (sent: number) => void): Promise<T> {
	const { promise, resolve, reject } = Promise.withResolvers<T>();
	const xhr = new XMLHttpRequest();
	xhr.open(method, BASE + path);
	if (file.type) xhr.setRequestHeader('content-type', file.type);
	xhr.upload.onprogress = (e) => {
		if (e.lengthComputable && e.total) onProgress?.(e.loaded / e.total);
	};
	xhr.onerror = () => reject(new Error('Can’t reach CRAM. Is `cram` still running?'));
	xhr.onload = () => {
		let body: unknown;
		try {
			body = xhr.responseText ? JSON.parse(xhr.responseText) : undefined;
		} catch {
			body = undefined;
		}
		if (xhr.status >= 200 && xhr.status < 300) return resolve(body as T);
		const err = body as ApiError | undefined;
		reject(new Error(err && typeof err.message === 'string' && err.message ? err.message : `${xhr.status} ${xhr.statusText}`.trim()));
	};
	xhr.send(file);
	return promise;
}

/** The name in `Content-Disposition` (`filename*=UTF-8''…` preferred over `filename="…"`). */
function attachmentName(header: string | null, fallback: string): string {
	if (!header) return fallback;
	const star = /filename\*\s*=\s*(?:UTF-8|utf-8)''([^;]+)/.exec(header);
	if (star) {
		try {
			return decodeURIComponent(star[1].trim());
		} catch {
			// malformed escape: try the plain parameter
		}
	}
	const plain = /filename\s*=\s*(?:"((?:[^"\\]|\\.)*)"|([^;]+))/.exec(header);
	const name = plain ? (plain[1]?.replace(/\\(.)/g, '$1') ?? plain[2]?.trim()) : '';
	return name || fallback;
}

async function download(method: string, path: string, body: unknown, fallback: string): Promise<Download> {
	const res = await request(method, path, body);
	return { blob: await res.blob(), filename: attachmentName(res.headers.get('content-disposition'), fallback) };
}

const enc = encodeURIComponent;

/** A message as a form: `body` as its JSON field `name`, the message's pictures as `image` files. */
function withPictures(name: string, body: unknown, pictures: Blob[]): FormData {
	const form = new FormData();
	form.append(name, JSON.stringify(body));
	pictures.forEach((p, i) => form.append('image', p, `picture-${i + 1}.${p.type.split('/')[1] ?? 'bin'}`));
	return form;
}

function sse(onEvent: (e: Event) => void, onState: (s: StreamState) => void): () => void {
	let source: EventSource | undefined;
	let timer: number | undefined;
	let delay = 500;
	let closed = false;
	const open = () => {
		if (closed) return;
		onState('connecting');
		source = new EventSource(`${BASE}/events`);
		source.onopen = () => {
			delay = 500;
			onState('open');
		};
		source.onmessage = (m: MessageEvent<string>) => {
			try {
				onEvent(JSON.parse(m.data) as Event);
			} catch {
				// a malformed line is skipped; the next event or refetch repairs the view
			}
		};
		source.onerror = () => {
			source?.close();
			if (closed) return;
			onState('retrying');
			timer = window.setTimeout(open, delay);
			delay = Math.min(15000, delay * 2);
		};
	};
	open();
	return () => {
		closed = true;
		clearTimeout(timer);
		source?.close();
	};
}

export const http: Api = {
	agent: () => call('GET', '/agent'),
	useKey: (key) => call('POST', '/agent/key', { key }),
	signInAgent: (account) => call('POST', '/agent/sign-in', { account }),
	signedInAgent: (account) => call('POST', '/agent/signed-in', { account }),
	courses: () => call('GET', '/courses'),
	createCourse: (b) => call('POST', '/courses', b),
	patchCourse: (id, b) => call('PATCH', `/courses/${enc(id)}`, b),
	deleteCourse: (id) => call('DELETE', `/courses/${enc(id)}`),
	folders: () => call('GET', '/folders'),
	createFolder: (b) => call('POST', '/folders', b),
	renameFolder: (id, b) => call('PATCH', `/folders/${enc(id)}`, b),
	addToFolder: (id, b) => call('POST', `/folders/${enc(id)}/courses`, b),
	removeFromFolder: (id, courseId) => call('DELETE', `/folders/${enc(id)}/courses/${enc(courseId)}`),
	deleteFolder: (id) => call('DELETE', `/folders/${enc(id)}`),
	createQuick(b, files) {
		const form = new FormData();
		form.append('quick', JSON.stringify(b));
		for (const f of files) form.append('file', f, f.name);
		return call('POST', '/quick', form);
	},
	graph: (id) => call('GET', `/courses/${enc(id)}/graph`),
	async uploadSources(courseId, files) {
		// one request per kind: the route takes one optional `kind` for every file in it
		const byKind = new Map<SourceKind, File[]>();
		for (const f of files) byKind.set(f.kind, [...(byKind.get(f.kind) ?? []), f.file]);
		const out: Source[] = [];
		for (const [kind, list] of byKind) {
			const form = new FormData();
			for (const f of list) form.append('file', f, f.name);
			form.append('kind', kind);
			out.push(...(await call<Source[]>('POST', `/courses/${enc(courseId)}/sources`, form)));
		}
		return out;
	},
	addLink: (courseId, b) => call('POST', `/courses/${enc(courseId)}/links`, b),
	checkLink: (b) => call('POST', '/links/check', b),
	sourceUrl: (id) => `${BASE}/sources/${enc(id)}/file`,
	sourceThumbUrl: (id) => `${BASE}/sources/${enc(id)}/thumb`,
	deleteSource: (id) => call('DELETE', `/sources/${enc(id)}`),
	acceptSource: (id) => call('POST', `/sources/${enc(id)}/accept`),
	patchSource: (id, patch) => call('PATCH', `/sources/${enc(id)}`, patch),
	build: (courseId, instructions, choices) => call('POST', `/courses/${enc(courseId)}/build`, { ...choices, instructions }),
	hear: (b) => call('POST', '/hear', b),
	tts: async (b) => (await request('POST', '/tts', b)).blob(),
	transcriber: () => call('GET', '/transcribe'),
	fetchTranscriber: () => call('POST', '/transcribe/model'),
	transcribe: (audio) => upload('POST', '/transcribe', audio),
	createUnit: (courseId, b) => call('POST', `/courses/${enc(courseId)}/units`, b),
	patchUnit: (id, b) => call('PATCH', `/units/${enc(id)}`, b),
	deleteUnit: (id) => call('DELETE', `/units/${enc(id)}`),
	startUnit: (id) => call('POST', `/units/${enc(id)}/start`),
	addPrereq: (b) => call('POST', '/prereqs', b),
	removePrereq: (b) => call('DELETE', '/prereqs', b),
	cards: (courseId, unitId) => call('GET', `/courses/${enc(courseId)}/cards${unitId ? `?unit=${enc(unitId)}` : ''}`),
	createCard: (b) => call('POST', '/cards', b),
	patchCard: (id, b) => call('PATCH', `/cards/${enc(id)}`, b),
	rewriteCard: (id, b) => call('POST', `/cards/${enc(id)}/rewrite`, b),
	deleteCard: (id) => call('DELETE', `/cards/${enc(id)}`),
	reviewQueue: (b) => call('POST', '/review/queue', b),
	grade: (b) => call('POST', '/review/grade', b),
	check: (b) => call('POST', '/review/check', b),
	quizzes: (courseId) => call('GET', `/courses/${enc(courseId)}/quizzes`),
	createQuiz: (courseId, b) => call('POST', `/courses/${enc(courseId)}/quizzes`, b),
	quiz: (id) => call('GET', `/quizzes/${enc(id)}`),
	quizProgress: (id) => call('GET', `/quizzes/${enc(id)}/progress`),
	stopQuiz: (id) => call('POST', `/quizzes/${enc(id)}/stop`),
	startQuiz: (id) => call('POST', `/quizzes/${enc(id)}/start`),
	answer: (id, b) => call('POST', `/quizzes/${enc(id)}/answer`, b),
	reflectAnswer: (id, b) => call('POST', `/quizzes/${enc(id)}/reflect`, b),
	finishQuiz: (id) => call('POST', `/quizzes/${enc(id)}/finish`),
	levels: (courseId) => call('GET', `/courses/${enc(courseId)}/levels`),
	moveLevel: (unitId, b) => call('POST', `/units/${enc(unitId)}/level`, b),
	fixLevel: (unitId) => call('POST', `/units/${enc(unitId)}/level/fix`),
	quizAtLevel: (unitId) => call('POST', `/units/${enc(unitId)}/level/quiz`),
	madeQuestions: (quizId) => call('GET', `/quizzes/${enc(quizId)}/made`),
	likeQuestion: (quizId, questionId, b) => call('POST', `/quizzes/${enc(quizId)}/questions/${enc(questionId)}/like`, b),
	likeWidget: (widgetId, b) => call('POST', `/widgets/${enc(widgetId)}/like`, b),
	flagQuestion: (quizId, questionId, b) => call('POST', `/quizzes/${enc(quizId)}/questions/${enc(questionId)}/flag`, b),
	flagWidget: (widgetId, b) => call('POST', `/widgets/${enc(widgetId)}/flag`, b),
	deleteQuiz: (id) => call('DELETE', `/quizzes/${enc(id)}`),
	plan: (courseId) => call('GET', `/courses/${enc(courseId)}/plan`),
	insights: (courseId) => call('GET', `/courses/${enc(courseId)}/insights`),
	chats: (courseId) => call('GET', `/courses/${enc(courseId)}/chats`),
	lessons: (courseId) => call('GET', `/courses/${enc(courseId)}/lessons`),
	createChat: (b, pictures = []) => call('POST', '/chats', withPictures('chat', b, pictures)),
	patchChat: (id, b) => call('PATCH', `/chats/${enc(id)}`, b),
	deleteChat: (id) => call('DELETE', `/chats/${enc(id)}`),
	messages: (chatId) => call('GET', `/chats/${enc(chatId)}/messages`),
	send: (chatId, b, pictures = []) => call('POST', `/chats/${enc(chatId)}/messages`, withPictures('message', b, pictures)),
	justTellMe: (chatId) => call('POST', `/chats/${enc(chatId)}/tell`),
	chatImageUrl: (chatId, image) => `${BASE}/chats/${enc(chatId)}/images/${enc(image.name)}`,
	stop: (chatId) => call('POST', `/chats/${enc(chatId)}/stop`),
	branch: (chatId, b) => call('POST', `/chats/${enc(chatId)}/branch`, b),
	goOverQuiz: (chatId, quizId) => call('POST', `/chats/${enc(chatId)}/quiz/${enc(quizId)}`),
	replyWidget: (widgetId, b) => call('POST', `/widgets/${enc(widgetId)}/reply`, b),
	replyLesson: (lessonId, b) => call('POST', `/lessons/${enc(lessonId)}/reply`, b),
	exportCourse: (courseId, b) => download('POST', `/courses/${enc(courseId)}/export`, b, 'course.cram'),
	publish: (courseId, b) => call('POST', `/courses/${enc(courseId)}/publish`, b),
	unpublish: (courseId) => call('DELETE', `/courses/${enc(courseId)}/publish`),
	probeBank: (courseId) => call('GET', `/courses/${enc(courseId)}/probes`),
	makeProbes: (courseId) => call('POST', `/courses/${enc(courseId)}/probes`),
	checkUpdate: (courseId, force) => call('GET', `/courses/${enc(courseId)}/update${force ? '?force=true' : ''}`),
	applyUpdate: (courseId) => call('POST', `/courses/${enc(courseId)}/update`),
	importPreview(from) {
		if (typeof from === 'string') return call('POST', '/import/preview', { url: from });
		const form = new FormData();
		form.append('file', from, from.name);
		return call('POST', '/import/preview', form);
	},
	importCourse: (token, choice) => call('POST', `/import/${enc(token)}`, choice ?? {}),
	startPriming: (courseId, b) => call('POST', `/courses/${enc(courseId)}/priming`, b),
	openPriming: async (courseId) => (await call<PrimingSession | null>('GET', `/courses/${enc(courseId)}/priming`)) ?? null,
	primingSession: (id) => call('GET', `/priming/${enc(id)}`),
	answerPriming: (id, b) => call('POST', `/priming/${enc(id)}/answer`, b),
	nextPriming: (id, b) => call('POST', `/priming/${enc(id)}/next`, b),
	strugglingPriming: (id, b) => call('POST', `/priming/${enc(id)}/struggling`, b),
	flagPriming: (id, questionId, b) => call('POST', `/priming/${enc(id)}/questions/${enc(questionId)}/flag`, b),
	ratePriming: (id, b) => call('POST', `/priming/${enc(id)}/rate`, b),
	finishPriming: (id) => call('POST', `/priming/${enc(id)}/finish`),
	abandonPriming: (id) => call('POST', `/priming/${enc(id)}/abandon`),
	skipPriming: (courseId) => call('POST', `/courses/${enc(courseId)}/priming/skip`),
	patchPrior: (unitId, b) => call('PATCH', `/units/${enc(unitId)}/prior`, b),
	sheet: (courseId) => call('GET', `/courses/${enc(courseId)}/sheet`),
	regenerateSheet: (courseId) => call('POST', `/courses/${enc(courseId)}/sheet`),
	setStruggling: (unitId, b) => call('PUT', `/units/${enc(unitId)}/struggling`, b),
	unitNotes: (unitId) => call('GET', `/units/${enc(unitId)}/notes`),
	writeNotes: (unitId) => call('POST', `/units/${enc(unitId)}/notes`),
	explainBack: (unitId, b) => call('POST', `/units/${enc(unitId)}/notes/explain`, b),
	sourcePage: (sourceId, page) => call('GET', `/sources/${enc(sourceId)}/pages/${page}`),
	notesStudy: (unitId) => call('GET', `/units/${enc(unitId)}/notes/study`),
	markPart: (unitId, body) => call('POST', `/units/${enc(unitId)}/notes/marks`, body),
	addHighlight: (unitId, body) => call('POST', `/units/${enc(unitId)}/notes/highlights`, body),
	removeHighlight: (unitId, highlightId) => call('DELETE', `/units/${enc(unitId)}/notes/highlights/${enc(highlightId)}`),
	unitPath: (unitId) => call('GET', `/units/${enc(unitId)}/path`),
	voice: (courseId) => call('GET', `/courses/${enc(courseId)}/voice`),
	writeVoice: (courseId, sourceId) => call('POST', `/courses/${enc(courseId)}/voice`, { sourceId }),
	patchVoice: (courseId, patch) => call('PATCH', `/courses/${enc(courseId)}/voice`, patch),
	voiceOff: (courseId) => call('DELETE', `/courses/${enc(courseId)}/voice`),
	scheduler: () => call('GET', '/scheduler'),
	fitScheduler: () => call('POST', '/scheduler/fit'),
	account: () => call('GET', '/account'),
	startSignIn: () => call('POST', '/auth/start'),
	signInStatus: () => call('GET', '/auth/status'),
	cancelSignIn: () => call('DELETE', '/auth/start'),
	signOut: () => call('POST', '/auth/signout'),
	deleteAccount: () => call('DELETE', '/account'),
	answerProfileOffer: (b) => call('POST', '/account/profile-offer', b),
	removeFromProfile: (shareId) => call('DELETE', `/profile/courses/${enc(shareId)}`),
	skipAccount: () => call('POST', '/account/skip'),
	localProfile: () => call('GET', '/profile/local'),
	putLocalProfile: (b) => call('PUT', '/profile/local', b),
	learningCatalog: () => call('GET', '/learning/catalog'),
	learning: () => call('GET', '/learning'),
	patchLearning: (b) => call('PATCH', '/learning', b),
	learningSuggestion: () => call('GET', '/learning/suggestion'),
	answerSuggestion: (b) => call('POST', '/learning/suggestion', b),
	putLocalPhoto: (photo, onProgress) => upload('PUT', '/profile/local/photo', photo, onProgress),
	deleteLocalPhoto: () => call('DELETE', '/profile/local/photo'),
	patchMe: (b) => call('PATCH', '/account/me', b),
	user: (id) => call('GET', `/users/${enc(id)}`),
	friends: () => call('GET', '/friends'),
	addFriend: (b) => call('POST', '/friends/requests', b),
	acceptFriend: (id) => call('POST', `/friends/requests/${enc(id)}/accept`),
	declineFriend: (id) => call('POST', `/friends/requests/${enc(id)}/decline`),
	removeFriend: (userId) => call('DELETE', `/friends/${enc(userId)}`),
	createInvite: () => call('POST', '/friends/invites'),
	redeemInvite: (code) => call('POST', '/friends/invites/redeem', { code }),
	cancelInvite: (id) => call('DELETE', `/friends/invites/${enc(id)}`),
	block: (userId) => call('POST', '/friends/blocks', { userId }),
	unblock: (userId) => call('DELETE', `/friends/blocks/${enc(userId)}`),
	inbox: () => call('GET', '/inbox'),
	openInbox: (id) => call('POST', `/inbox/${enc(id)}/open`),
	dismissInbox: (id) => call('DELETE', `/inbox/${enc(id)}`),
	sendCourse: (courseId, b) => call('POST', `/courses/${enc(courseId)}/send`, b),
	together: () => call('GET', '/together'),
	roomAddresses: () => call('GET', '/together/addresses'),
	hostRoom: (b) => call('POST', '/together/host', b),
	joinRoom: (b) => call('POST', '/together/join', b),
	leaveRoom: () => call('POST', '/together/leave'),
	roomProgress: (b) => call('POST', '/together/progress', b),
	roomSay: (b) => call('POST', '/together/chat', b),
	roomTimer: (b) => call('POST', '/together/timer', b),
	startDuel: (b) => call('POST', '/together/duel', b),
	rematch: () => call('POST', '/together/duel/rematch'),
	duelAnswer: (b) => call('POST', '/together/duel/answer', b),
	subscribe: sse
};

/** The active implementation (a live binding: `boot` may swap in the fixture before the first render). */
export let api: Api = http;
/** True when the demo course is showing instead of the real server. */
export let demo = false;

function wantsFixture(): boolean {
	if (!import.meta.env.DEV) return false;
	if (import.meta.env.VITE_FIXTURE === '1') return true;
	const q = new URLSearchParams(location.search).get('fixture');
	if (q === '1') sessionStorage.setItem('cram.fixture', '1');
	if (q === '0') sessionStorage.removeItem('cram.fixture');
	return sessionStorage.getItem('cram.fixture') === '1';
}

let booted = false;
export async function boot(): Promise<void> {
	if (booted) return;
	booted = true;
	if (import.meta.env.DEV && wantsFixture()) {
		// dynamic on purpose: the demo data only loads when asked for, and production builds never reach this branch
		const { createFixture } = await import('./fixture.ts');
		api = createFixture();
		demo = true;
	}
}
