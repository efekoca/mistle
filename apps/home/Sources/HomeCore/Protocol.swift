// What Home and the agent say to each other: one JSON object a line, its kind in `type`. The agent
// defines it (crates/effects-core/src/ipc.rs); both sides test against crates/effects-core/protocol.jsonl.

import Foundation

public let protocolVersion = 3

public enum FlakeMode: String, Codable, CaseIterable, Sendable {
    case natural, subtle, rich

    public var title: String {
        switch self {
        case .natural: tr("Natural")
        case .subtle: tr("Subtle")
        case .rich: tr("Rich")
        }
    }
}

public enum FlakeSize: String, Codable, CaseIterable, Sendable {
    case small, medium

    public var title: String {
        switch self {
        case .small: tr("Small")
        case .medium: tr("Medium")
        }
    }
}

public enum CatCoat: String, Codable, CaseIterable, Sendable {
    case ginger, grey, black, white

    public var title: String {
        switch self {
        case .ginger: tr("Ginger")
        case .grey: tr("Gray")
        case .black: tr("Black")
        case .white: tr("White")
        }
    }
}

// An unknown or malformed optional setting must not discard the rest of a v3 state.
// Commands still require a valid value.
private extension KeyedDecodingContainer {
    func decodeIfPresent(_ type: CatCoat.Type, forKey key: Key) -> CatCoat? {
        try? decode(type, forKey: key)
    }

    func decodeIfPresent(_ type: Language.Type, forKey key: Key) -> Language? {
        try? decode(type, forKey: key)
    }

    func decodeIfPresent(_ type: FlakeMode.Type, forKey key: Key) -> FlakeMode? {
        try? decode(type, forKey: key)
    }

    func decodeIfPresent(_ type: FlakeSize.Type, forKey key: Key) -> FlakeSize? {
        try? decode(type, forKey: key)
    }

    func decodeIfPresent(_ type: Snowballs.Type, forKey key: Key) -> Snowballs? {
        guard let counts = try? decode(type, forKey: key),
              UInt32(exactly: counts.loose) != nil, UInt32(exactly: counts.snowmen) != nil
        else { return nil }
        return counts
    }

    func decodeIfPresent(_ type: Memory.Type, forKey key: Key) -> Memory? {
        try? decode(type, forKey: key)
    }

    func decodeIfPresent(_ type: Command.Type, forKey key: Key) -> Command? {
        try? decode(type, forKey: key)
    }
}

/// Loose balls and whole snowmen on one or more displays.
public struct Snowballs: Codable, Equatable, Sendable {
    public var loose: Int
    public var snowmen: Int

    public init(loose: Int, snowmen: Int) {
        self.loose = loose
        self.snowmen = snowmen
    }
}

/// The recipe of the moment two balls first became a snowman; a third ball grows it while offered.
/// A tree, scene and weather decoded from a recipe code.
public struct Recipe: Codable, Equatable, Sendable {
    public var tree: TreeDesign
    public var scene: String
    public var density: String
    /// The preset that blows, or the breeze's ceiling while it rests.
    public var wind: String
    public var windResting: Bool
    public var snowmanStyle: SnowmanStyle
    public var flakeMode: FlakeMode
    public var flakeSize: FlakeSize
}

public struct RecipeTrial: Codable, Equatable, Sendable {
    public var code: String
    public var recipe: Recipe
}

public struct Memory: Codable, Equatable, Sendable {
    public enum Light: String, Codable, Sendable {
        case morning, day, evening, night
    }

    public var style: SnowmanStyle
    public var balls: Int
    /// Presets to preview when trying that weather again.
    public var wind: String
    public var density: String
    public var light: Light
    /// False while the card is only offered.
    public var kept: Bool
}

public enum ObjectLayer: String, Codable, CaseIterable, Sendable {
    case behind, moving, front

    public var title: String {
        switch self {
        case .behind: tr("Behind")
        case .moving: tr("While Moving")
        case .front: tr("In Front")
        }
    }
}

public enum SnowmanStyle: String, Codable, CaseIterable, Sendable {
    case plain
    case topHat = "top_hat"
    case beanie

    public var title: String {
        switch self {
        case .plain: tr("Plain")
        case .topHat: tr("Top Hat")
        case .beanie: tr("Beanie")
        }
    }
}

public enum MotionLevel: String, Codable, CaseIterable, Sendable {
    case gentle, natural, vivid

    public var title: String {
        switch self {
        case .gentle: tr("Gentle")
        case .natural: tr("Natural")
        case .vivid: tr("Vivid")
        }
    }
}

/// Home to the agent. Settings use explicit values so updates never toggle twice.
public enum Command: Codable, Equatable, Sendable {
    case refresh
    case setLanguage(Language)
    case setDensity(String)
    case setFlakeMode(FlakeMode)
    case setFlakeSize(FlakeSize)
    /// Stops or starts the falling snow alone.
    case setSnowfall(Bool)
    /// Lets snow and wind come and go by themselves.
    case setAutomaticWeather(Bool)
    case setWind(String)
    /// Forgets the chosen wind, so the default breeze rests over the day again.
    case restWind
    /// Keeps the wind as strong as it is on screen now.
    case holdWind
    case setFps(Int)
    case setPaused(Bool)
    case startBreak(minutes: Int)
    case endBreak
    case setDockSupport(Bool)
    case setKeepWindowsClean(Bool)
    /// Percent of the falling snow that shows in front of windows.
    case setWindowSnow(Int)
    case setScreen(key: String, on: Bool)
    /// Puts the winter wallpaper on every screen, or what they showed before back.
    case setWallpaper(Bool)
    case setTree(TreeDesign)
    case setTreeGifts(TreeGifts)
    case setTreeSize(Int)
    case setObjectLayer(ObjectLayer)
    case setSnowmanStyle(SnowmanStyle)
    case resetTreePositions
    case runSnowplow
    case setCatEnabled(Bool)
    case setCozyBox(Bool)
    case setCatPurr(Bool)
    case setCatCoat(CatCoat)
    case setCatSize(Int)
    case setCatName(String)
    case inviteHesper
    case endHesperVisit
    case setHesperAuto(Bool)
    case setSnowplowAuto(Bool)
    /// Desktop actions without a screen key follow the pointer.
    case makeSnowball(screen: String?)
    case stackSnowballs(screen: String?)
    case separateSnowman(screen: String?)
    /// Send only after the user confirms.
    case removeSnowballs(all: Bool, screen: String? = nil, confirmed: Snowballs? = nil)
    case keepMemory
    case forgetMemory
    case setWallpaperMotion(Bool)
    case setWallpaperMotionLevel(MotionLevel)
    case setWallpaperMotionDetails(Bool)
    case setWallpaperScene(String)
    case checkForUpdates
    case setAutomaticChecks(Bool)
    case setLaunchAtLogin(Bool)
    /// Shows presets on screen without saving them, until `endPreview` or Home leaves.
    case preview(density: String?, wind: String?)
    case endPreview
    /// Shows a recipe's weather on screen and its tree and scene in `recipeTrial`.
    case previewRecipe(String)
    /// Applies all of a recipe or none of it. It never turns the wallpaper on.
    case applyRecipe(String)
    case undoRemoveSnowballs
    case dismissCrashReport(reportMs: UInt64)
    case resetEffects
    case quit

    private enum Key: String, CodingKey {
        case type, name, fps, paused, minutes, on, enabled, key, density, mode, size, wind, scene, level
        case tree, gifts, percent, layer, style, coat, all, screen, code, reportMs, confirmed, language
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Key.self)
        switch try c.decode(String.self, forKey: .type) {
        case "refresh": self = .refresh
        case "set_language": self = .setLanguage(try c.decode(Language.self, forKey: .language))
        case "set_density": self = .setDensity(try c.decode(String.self, forKey: .name))
        case "set_flake_mode": self = .setFlakeMode(try c.decode(FlakeMode.self, forKey: .mode))
        case "set_flake_size": self = .setFlakeSize(try c.decode(FlakeSize.self, forKey: .size))
        case "set_snowfall": self = .setSnowfall(try c.decode(Bool.self, forKey: .on))
        case "set_automatic_weather": self = .setAutomaticWeather(try c.decode(Bool.self, forKey: .on))
        case "set_wind": self = .setWind(try c.decode(String.self, forKey: .name))
        case "rest_wind": self = .restWind
        case "hold_wind": self = .holdWind
        case "set_fps": self = .setFps(try c.decode(Int.self, forKey: .fps))
        case "set_paused": self = .setPaused(try c.decode(Bool.self, forKey: .paused))
        case "start_break": self = .startBreak(minutes: try c.decode(Int.self, forKey: .minutes))
        case "end_break": self = .endBreak
        case "set_dock_support": self = .setDockSupport(try c.decode(Bool.self, forKey: .on))
        case "set_keep_windows_clean": self = .setKeepWindowsClean(try c.decode(Bool.self, forKey: .on))
        case "set_window_snow": self = .setWindowSnow(try c.decode(Int.self, forKey: .percent))
        case "set_screen":
            self = .setScreen(key: try c.decode(String.self, forKey: .key), on: try c.decode(Bool.self, forKey: .on))
        case "set_tree": self = .setTree(try c.decode(TreeDesign.self, forKey: .tree))
        case "set_tree_gifts": self = .setTreeGifts(try c.decode(TreeGifts.self, forKey: .gifts))
        case "set_tree_size": self = .setTreeSize(try c.decode(Int.self, forKey: .percent))
        case "set_object_layer": self = .setObjectLayer(try c.decode(ObjectLayer.self, forKey: .layer))
        case "set_snowman_style": self = .setSnowmanStyle(try c.decode(SnowmanStyle.self, forKey: .style))
        case "reset_tree_positions": self = .resetTreePositions
        case "set_cozy_box": self = .setCozyBox(try c.decode(Bool.self, forKey: .on))
        case "set_cat_purr": self = .setCatPurr(try c.decode(Bool.self, forKey: .on))
        case "set_cat_enabled": self = .setCatEnabled(try c.decode(Bool.self, forKey: .enabled))
        case "set_cat_name": self = .setCatName(try c.decode(String.self, forKey: .name))
        case "set_cat_coat": self = .setCatCoat(try c.decode(CatCoat.self, forKey: .coat))
        case "set_cat_size": self = .setCatSize(try c.decode(Int.self, forKey: .percent))
        case "invite_hesper": self = .inviteHesper
        case "end_hesper_visit": self = .endHesperVisit
        case "set_hesper_auto": self = .setHesperAuto(try c.decode(Bool.self, forKey: .enabled))
        case "run_snowplow": self = .runSnowplow
        case "set_snowplow_auto": self = .setSnowplowAuto(try c.decode(Bool.self, forKey: .on))
        case "make_snowball": self = .makeSnowball(screen: try c.decodeIfPresent(String.self, forKey: .screen))
        case "stack_snowballs": self = .stackSnowballs(screen: try c.decodeIfPresent(String.self, forKey: .screen))
        case "separate_snowman": self = .separateSnowman(screen: try c.decodeIfPresent(String.self, forKey: .screen))
        case "remove_snowballs":
            self = .removeSnowballs(
                all: try c.decodeIfPresent(Bool.self, forKey: .all) ?? false,
                screen: try c.decodeIfPresent(String.self, forKey: .screen),
                confirmed: c.decodeIfPresent(Snowballs.self, forKey: .confirmed))
        case "keep_memory": self = .keepMemory
        case "forget_memory": self = .forgetMemory
        case "set_wallpaper": self = .setWallpaper(try c.decode(Bool.self, forKey: .on))
        case "set_wallpaper_motion": self = .setWallpaperMotion(try c.decode(Bool.self, forKey: .on))
        case "set_wallpaper_motion_level":
            self = .setWallpaperMotionLevel(try c.decode(MotionLevel.self, forKey: .level))
        case "set_wallpaper_motion_details":
            self = .setWallpaperMotionDetails(try c.decode(Bool.self, forKey: .on))
        case "set_wallpaper_scene": self = .setWallpaperScene(try c.decode(String.self, forKey: .scene))
        case "check_for_updates": self = .checkForUpdates
        case "set_automatic_checks": self = .setAutomaticChecks(try c.decode(Bool.self, forKey: .on))
        case "set_launch_at_login": self = .setLaunchAtLogin(try c.decode(Bool.self, forKey: .on))
        case "preview":
            self = .preview(
                density: try c.decodeIfPresent(String.self, forKey: .density),
                wind: try c.decodeIfPresent(String.self, forKey: .wind))
        case "end_preview": self = .endPreview
        case "preview_recipe": self = .previewRecipe(try c.decode(String.self, forKey: .code))
        case "apply_recipe": self = .applyRecipe(try c.decode(String.self, forKey: .code))
        case "undo_remove_snowballs": self = .undoRemoveSnowballs
        case "dismiss_crash_report": self = .dismissCrashReport(reportMs: try c.decode(UInt64.self, forKey: .reportMs))
        case "reset_effects": self = .resetEffects
        case "quit": self = .quit
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: c, debugDescription: "unknown command \(other)")
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: Key.self)
        switch self {
        case .refresh:
            try c.encode("refresh", forKey: .type)
        case .setLanguage(let language):
            try c.encode("set_language", forKey: .type)
            try c.encode(language, forKey: .language)
        case .setDensity(let name):
            try c.encode("set_density", forKey: .type)
            try c.encode(name, forKey: .name)
        case .setFlakeMode(let mode):
            try c.encode("set_flake_mode", forKey: .type)
            try c.encode(mode, forKey: .mode)
        case .setFlakeSize(let size):
            try c.encode("set_flake_size", forKey: .type)
            try c.encode(size, forKey: .size)
        case .setSnowfall(let on):
            try c.encode("set_snowfall", forKey: .type)
            try c.encode(on, forKey: .on)
        case .setAutomaticWeather(let on):
            try c.encode("set_automatic_weather", forKey: .type)
            try c.encode(on, forKey: .on)
        case .setWind(let name):
            try c.encode("set_wind", forKey: .type)
            try c.encode(name, forKey: .name)
        case .restWind:
            try c.encode("rest_wind", forKey: .type)
        case .holdWind:
            try c.encode("hold_wind", forKey: .type)
        case .setFps(let fps):
            try c.encode("set_fps", forKey: .type)
            try c.encode(fps, forKey: .fps)
        case .setPaused(let paused):
            try c.encode("set_paused", forKey: .type)
            try c.encode(paused, forKey: .paused)
        case .startBreak(let minutes):
            try c.encode("start_break", forKey: .type)
            try c.encode(minutes, forKey: .minutes)
        case .endBreak:
            try c.encode("end_break", forKey: .type)
        case .setDockSupport(let on):
            try c.encode("set_dock_support", forKey: .type)
            try c.encode(on, forKey: .on)
        case .setKeepWindowsClean(let on):
            try c.encode("set_keep_windows_clean", forKey: .type)
            try c.encode(on, forKey: .on)
        case .setWindowSnow(let percent):
            try c.encode("set_window_snow", forKey: .type)
            try c.encode(percent, forKey: .percent)
        case .setScreen(let key, let on):
            try c.encode("set_screen", forKey: .type)
            try c.encode(key, forKey: .key)
            try c.encode(on, forKey: .on)
        case .setTree(let tree):
            try c.encode("set_tree", forKey: .type)
            try c.encode(tree, forKey: .tree)
        case .setTreeGifts(let gifts):
            try c.encode("set_tree_gifts", forKey: .type)
            try c.encode(gifts, forKey: .gifts)
        case .setTreeSize(let percent):
            try c.encode("set_tree_size", forKey: .type)
            try c.encode(percent, forKey: .percent)
        case .setObjectLayer(let layer):
            try c.encode("set_object_layer", forKey: .type)
            try c.encode(layer, forKey: .layer)
        case .setSnowmanStyle(let style):
            try c.encode("set_snowman_style", forKey: .type)
            try c.encode(style, forKey: .style)
        case .resetTreePositions:
            try c.encode("reset_tree_positions", forKey: .type)
        case .setCozyBox(let on):
            try c.encode("set_cozy_box", forKey: .type)
            try c.encode(on, forKey: .on)
        case .setCatPurr(let on):
            try c.encode("set_cat_purr", forKey: .type)
            try c.encode(on, forKey: .on)
        case .setCatEnabled(let enabled):
            try c.encode("set_cat_enabled", forKey: .type)
            try c.encode(enabled, forKey: .enabled)
        case .setCatName(let name):
            try c.encode("set_cat_name", forKey: .type)
            try c.encode(name, forKey: .name)
        case .setCatCoat(let coat):
            try c.encode("set_cat_coat", forKey: .type)
            try c.encode(coat, forKey: .coat)
        case .setCatSize(let percent):
            try c.encode("set_cat_size", forKey: .type)
            try c.encode(percent, forKey: .percent)
        case .inviteHesper:
            try c.encode("invite_hesper", forKey: .type)
        case .endHesperVisit:
            try c.encode("end_hesper_visit", forKey: .type)
        case .setHesperAuto(let enabled):
            try c.encode("set_hesper_auto", forKey: .type)
            try c.encode(enabled, forKey: .enabled)
        case .runSnowplow:
            try c.encode("run_snowplow", forKey: .type)
        case .setSnowplowAuto(let on):
            try c.encode("set_snowplow_auto", forKey: .type)
            try c.encode(on, forKey: .on)
        case .makeSnowball(let screen):
            try c.encode("make_snowball", forKey: .type)
            try c.encodeIfPresent(screen, forKey: .screen)
        case .stackSnowballs(let screen):
            try c.encode("stack_snowballs", forKey: .type)
            try c.encodeIfPresent(screen, forKey: .screen)
        case .separateSnowman(let screen):
            try c.encode("separate_snowman", forKey: .type)
            try c.encodeIfPresent(screen, forKey: .screen)
        case .removeSnowballs(let all, let screen, let confirmed):
            try c.encode("remove_snowballs", forKey: .type)
            if all { try c.encode(all, forKey: .all) }
            try c.encodeIfPresent(confirmed, forKey: .confirmed)
            try c.encodeIfPresent(screen, forKey: .screen)
        case .keepMemory:
            try c.encode("keep_memory", forKey: .type)
        case .forgetMemory:
            try c.encode("forget_memory", forKey: .type)
        case .setWallpaper(let on):
            try c.encode("set_wallpaper", forKey: .type)
            try c.encode(on, forKey: .on)
        case .setWallpaperMotion(let on):
            try c.encode("set_wallpaper_motion", forKey: .type)
            try c.encode(on, forKey: .on)
        case .setWallpaperMotionLevel(let level):
            try c.encode("set_wallpaper_motion_level", forKey: .type)
            try c.encode(level, forKey: .level)
        case .setWallpaperMotionDetails(let on):
            try c.encode("set_wallpaper_motion_details", forKey: .type)
            try c.encode(on, forKey: .on)
        case .setWallpaperScene(let scene):
            try c.encode("set_wallpaper_scene", forKey: .type)
            try c.encode(scene, forKey: .scene)
        case .checkForUpdates:
            try c.encode("check_for_updates", forKey: .type)
        case .setAutomaticChecks(let on):
            try c.encode("set_automatic_checks", forKey: .type)
            try c.encode(on, forKey: .on)
        case .setLaunchAtLogin(let on):
            try c.encode("set_launch_at_login", forKey: .type)
            try c.encode(on, forKey: .on)
        case .preview(let density, let wind):
            try c.encode("preview", forKey: .type)
            try c.encodeIfPresent(density, forKey: .density)
            try c.encodeIfPresent(wind, forKey: .wind)
        case .endPreview:
            try c.encode("end_preview", forKey: .type)
        case .previewRecipe(let code):
            try c.encode("preview_recipe", forKey: .type)
            try c.encode(code, forKey: .code)
        case .applyRecipe(let code):
            try c.encode("apply_recipe", forKey: .type)
            try c.encode(code, forKey: .code)
        case .undoRemoveSnowballs:
            try c.encode("undo_remove_snowballs", forKey: .type)
        case .dismissCrashReport(let reportMs):
            try c.encode("dismiss_crash_report", forKey: .type)
            try c.encode(reportMs, forKey: .reportMs)
        case .resetEffects:
            try c.encode("reset_effects", forKey: .type)
        case .quit:
            try c.encode("quit", forKey: .type)
        }
    }
}

/// How things stand in the agent; it sends this on connecting and after every change.
public struct AgentState: Codable, Equatable, Sendable {
    public var version: Int
    /// The language of the agent's messages. Names, such as presets and `status`, stay in English.
    public var language: Language?
    /// Preset names, lightest and calmest first.
    public var densities: [String]
    public var winds: [String]
    public var frameRates: [Int]
    /// The saved choices, whatever a preview shows.
    public var density: String
    /// Older v3 agents only draw soft flakes.
    public var flakeMode: FlakeMode?
    public var flakeSize: FlakeSize?
    /// Older v3 agents always snow, at the chosen density and wind.
    public var snowfall: Bool?
    public var automaticWeather: Bool?
    public var wind: String
    public var fps: Int
    public var paused: Bool
    /// Older agents omit the limit and do not accept break commands.
    public var breakMaxMinutes: Int?
    /// Unix milliseconds, present only during a break.
    public var breakUntilMs: Int64?
    public var pausedManually: Bool?
    /// The menu's status line.
    public var status: String
    public var settingsError: String?
    public var dockSupport: DockSupport
    public var keepWindowsClean: Bool
    /// Older v3 agents always show full snow in front of windows.
    public var windowSnow: Int?
    public var screens: [Screen]
    public var previewing: Bool
    public var tree: TreeDesign?
    public var treeGifts: TreeGifts?
    /// Older v3 agents only support horizontal dragging.
    public var treeSize: Int?
    /// Older v3 agents do not offer a choice of window layer.
    public var objectLayer: ObjectLayer?
    /// Older v3 agents only stack plain snowballs.
    public var snowmanStyle: SnowmanStyle?
    /// Older v3 agents omit the snowplow fields.
    public var snowplowAuto: Bool?
    public var snowplowRunning: Bool?
    public var snowplowAvailable: Bool?
    public var catEnabled: Bool?
    public var cozyBox: Bool?
    public var catPurr: Bool?
    public var catCoat: CatCoat?
    /// Older v3 agents only know one size.
    public var catSize: Int?
    public var catName: String?
    public var catDefaultName: String?
    public var catNameLimit: Int?
    /// Preview agents report both fields when visits are supported.
    public var hesperAuto: Bool?
    public var hesperRunning: Bool?
    public var hesperAvailable: Bool?
    public var wallpaper: Bool
    /// This build has wallpapers to put on.
    public var wallpaperAvailable: Bool
    /// Older v3 agents omit the gallery and only understand setWallpaper.
    public var wallpaperScenes: [String]?
    public var wallpaperScene: String?
    public var wallpaperBlocker: String?
    public var wallpaperChanging: Bool?
    /// Missing when the agent does not support scene motion.
    public var wallpaperMotion: Bool?
    /// Older v3 agents with motion support animate only Aurora Fjord.
    public var wallpaperMotionScenes: [String]?
    /// Older v3 agents may support only the motion switch.
    public var wallpaperMotionLevel: MotionLevel?
    /// Missing when the agent does not support extra details.
    public var wallpaperMotionDetails: Bool?
    public var updates: Updates?
    public var launchAtLogin: Bool
    public var launchAtLoginAvailable: Bool
    public var launchAtLoginRequiresApproval: Bool?
    public var powerSaving: Bool
    /// The untouched default wind rests over the day; choosing a wind keeps it steady.
    public var windResting: Bool?
    /// Keep Steady froze the wind below full strength. Older v3 agents only keep a chosen wind
    /// at full strength.
    public var windHeld: Bool?
    public var snowballs: Snowballs?
    /// Ball radii in points, bottom first, of the tallest snowman on the current screens.
    public var snowman: [Double]?
    public var memory: Memory?
    /// The code for the tree, scene and weather in use. Older agents have no recipes.
    public var recipe: String?
    public var recipeTrial: RecipeTrial?
    /// Saving the desktop objects failed, so they may not survive a restart.
    public var objectsError: String?
    public var undoSnowballs: Snowballs?
    public var restoredSnowballs: Snowballs?
    public var crashReportMs: UInt64?
    /// Present on agents supporting Reset Effects and Prepare to Remove.
    public var wallpaperRestoreKeys: [String]?
    public var applied: Command?

    public init(
        version: Int = protocolVersion, densities: [String], winds: [String], frameRates: [Int],
        density: String, wind: String, fps: Int, paused: Bool, status: String,
        dockSupport: DockSupport, keepWindowsClean: Bool, screens: [Screen], previewing: Bool,
        wallpaper: Bool, wallpaperAvailable: Bool, launchAtLogin: Bool,
        launchAtLoginAvailable: Bool, powerSaving: Bool
    ) {
        self.version = version
        self.densities = densities
        self.winds = winds
        self.frameRates = frameRates
        self.density = density
        self.wind = wind
        self.fps = fps
        self.paused = paused
        self.status = status
        self.dockSupport = dockSupport
        self.keepWindowsClean = keepWindowsClean
        self.screens = screens
        self.previewing = previewing
        self.wallpaper = wallpaper
        self.wallpaperAvailable = wallpaperAvailable
        self.launchAtLogin = launchAtLogin
        self.launchAtLoginAvailable = launchAtLoginAvailable
        self.powerSaving = powerSaving
    }
}

public struct Updates: Codable, Equatable, Sendable {
    public var automatic: Bool
    public var canCheck: Bool
    public var lastCheckMs: Int64?
    public var availableVersion: String?
}

public enum DockSupport: String, Codable, Sendable {
    case off
    /// On, without Accessibility: the Dock's place is estimated.
    case estimated
    case exact
}

public struct Screen: Codable, Equatable, Identifiable, Sendable {
    /// Stays the same across replugging and launches.
    public var key: String
    public var name: String
    public var on: Bool
    /// Why this screen shows no effects right now, when it is on.
    public var pausedReason: String?
    /// Present when desktop actions accept this screen's key.
    public var snowballs: Snowballs?
    public var undoSnowballs: Snowballs?
    public var id: String { key }

    public init(key: String, name: String, on: Bool, pausedReason: String? = nil, snowballs: Snowballs? = nil) {
        self.key = key
        self.name = name
        self.on = on
        self.pausedReason = pausedReason
        self.snowballs = snowballs
    }
}

extension AgentState {
    /// Numbers twins by key so changing the main display doesn't swap their names.
    var namedScreens: [Screen] {
        screens.map { display in
            let earlier = screens.count { $0.name == display.name && $0.key < display.key }
            var named = display
            if earlier > 0 { named.name += " (\(earlier + 1))" }
            return named
        }
    }
}

struct IncompatibleVersion: Error {
    let version: Int
}

/// The agent to Home.
public enum Message: Codable, Equatable, Sendable {
    case state(AgentState)
    /// A line the agent could not act on.
    case error(String)

    private enum Key: String, CodingKey {
        case type, message, version
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Key.self)
        switch try c.decode(String.self, forKey: .type) {
        case "state":
            // Other versions may have an entirely different state payload.
            let version = try c.decode(UInt32.self, forKey: .version)
            guard version > 0 else {
                throw DecodingError.dataCorruptedError(forKey: .version, in: c, debugDescription: "invalid version")
            }
            guard version == protocolVersion else { throw IncompatibleVersion(version: Int(version)) }
            var state = try AgentState(from: decoder)
            if let size = state.treeSize, !(60...150).contains(size) { state.treeSize = nil }
            if let size = state.catSize, !(80...200).contains(size) { state.catSize = nil }
            if let snow = state.windowSnow, !(0...100).contains(snow) { state.windowSnow = nil }
            self = .state(state)
        case "error": self = .error(try c.decode(String.self, forKey: .message))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: c, debugDescription: "unknown message \(other)")
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: Key.self)
        switch self {
        case .state(let state):
            try c.encode("state", forKey: .type)
            try state.encode(to: encoder)
        case .error(let message):
            try c.encode("error", forKey: .type)
            try c.encode(message, forKey: .message)
        }
    }
}

public enum Wire {
    public static func decoder() -> JSONDecoder {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        return d
    }

    public static func encoder() -> JSONEncoder {
        let e = JSONEncoder()
        e.keyEncodingStrategy = .convertToSnakeCase
        return e
    }

    /// A command as a line.
    public static func line(_ command: Command) -> Data {
        var data = (try? encoder().encode(command)) ?? Data()
        data.append(0x0A)
        return data
    }
}
