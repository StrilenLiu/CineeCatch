import UIKit
import UniformTypeIdentifiers

@objc(ShareViewController)
final class ShareViewController: UIViewController {
    private var started = false
    private let statusLabel = UILabel()

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor.black.withAlphaComponent(0.45)

        let card = UIView()
        card.backgroundColor = UIColor(red: 0.09, green: 0.12, blue: 0.20, alpha: 0.96)
        card.layer.cornerRadius = 16
        card.layer.borderWidth = 1
        card.layer.borderColor = UIColor(red: 0.31, green: 0.55, blue: 1.0, alpha: 0.45).cgColor
        card.translatesAutoresizingMaskIntoConstraints = false

        let spinner = UIActivityIndicatorView(style: .medium)
        spinner.color = .white
        spinner.startAnimating()
        spinner.translatesAutoresizingMaskIntoConstraints = false

        statusLabel.text = "正在导入至 CineeCatch 妙捕…"
        statusLabel.textColor = .white
        statusLabel.font = UIFont.systemFont(ofSize: 15, weight: .semibold)
        statusLabel.textAlignment = .center
        statusLabel.translatesAutoresizingMaskIntoConstraints = false

        card.addSubview(spinner)
        card.addSubview(statusLabel)
        view.addSubview(card)

        NSLayoutConstraint.activate([
            card.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            card.centerYAnchor.constraint(equalTo: view.centerYAnchor),
            card.widthAnchor.constraint(greaterThanOrEqualToConstant: 240),
            card.heightAnchor.constraint(equalToConstant: 88),
            spinner.centerXAnchor.constraint(equalTo: card.centerXAnchor),
            spinner.topAnchor.constraint(equalTo: card.topAnchor, constant: 18),
            statusLabel.topAnchor.constraint(equalTo: spinner.bottomAnchor, constant: 10),
            statusLabel.leadingAnchor.constraint(equalTo: card.leadingAnchor, constant: 18),
            statusLabel.trailingAnchor.constraint(equalTo: card.trailingAnchor, constant: -18),
        ])
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard !started else { return }
        started = true
        processSharedItems()
    }

    private func processSharedItems() {
        let items = (extensionContext?.inputItems as? [NSExtensionItem]) ?? []
        var providers: [NSItemProvider] = []
        for item in items {
            if let atts = item.attachments {
                providers.append(contentsOf: atts)
            }
        }
        guard !providers.isEmpty else {
            finishExtension()
            return
        }

        let group = DispatchGroup()
        let lock = NSLock()
        var collected: [(String, Data)] = []
        let appGroupDir = FileManager.default
            .containerURL(forSecurityApplicationGroupIdentifier: "group.com.strilen.cineecatch")?
            .appendingPathComponent("SharedInbox", isDirectory: true)
        if let dir = appGroupDir {
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        }
        var savedToGroupCount = 0

        for (index, provider) in providers.enumerated() {
            let typeId: String
            if provider.hasItemConformingToTypeIdentifier(UTType.image.identifier) {
                typeId = UTType.image.identifier
            } else if provider.hasItemConformingToTypeIdentifier(UTType.movie.identifier) {
                typeId = UTType.movie.identifier
            } else if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                typeId = UTType.fileURL.identifier
            } else if provider.hasItemConformingToTypeIdentifier(UTType.data.identifier) {
                typeId = UTType.data.identifier
            } else if provider.hasItemConformingToTypeIdentifier(UTType.item.identifier) {
                typeId = UTType.item.identifier
            } else {
                continue
            }

            group.enter()
            provider.loadFileRepresentation(forTypeIdentifier: typeId) { url, _ in
                defer { group.leave() }
                guard let fileURL = url else { return }
                let origName = fileURL.lastPathComponent
                let ext = fileURL.pathExtension.isEmpty
                    ? (typeId == UTType.movie.identifier ? "mov" : "jpg")
                    : fileURL.pathExtension
                let safeName = origName.isEmpty
                    ? "IMG_\(Int(Date().timeIntervalSince1970))_\(index + 1).\(ext)"
                    : origName

                // Channel A: Copy directly into App Group container when provisioned (supports large videos with zero RAM)
                if let dir = appGroupDir {
                    var target = dir.appendingPathComponent(safeName)
                    if FileManager.default.fileExists(atPath: target.path) {
                        let base = (safeName as NSString).deletingPathExtension
                        target = dir.appendingPathComponent("\(base)_\(index + 1).\(ext)")
                    }
                    if (try? FileManager.default.copyItem(at: fileURL, to: target)) != nil {
                        lock.lock()
                        savedToGroupCount += 1
                        lock.unlock()
                        return
                    }
                }

                // Channel B: Zero-entitlement UIPasteboard handoff (works on 100% of Sideloadly / AltStore sideloaded IPAs!)
                if let data = try? Data(contentsOf: fileURL), !data.isEmpty {
                    lock.lock()
                    collected.append((safeName, data))
                    lock.unlock()
                }
            }
        }

        group.notify(queue: .main) { [weak self] in
            guard let self = self else { return }
            if !collected.isEmpty {
                var manifest: [[String]] = []
                var pbItem: [String: Any] = [:]
                var totalBytes = 0
                let maxPbBytes = 48 * 1024 * 1024
                var usedNames: [String: Int] = [:]
                for (idx, pair) in collected.enumerated() {
                    if totalBytes + pair.1.count > maxPbBytes && !manifest.isEmpty {
                        break
                    }
                    let keyLower = pair.0.lowercased()
                    let count = usedNames[keyLower] ?? 0
                    usedNames[keyLower] = count + 1
                    let finalName: String
                    if count == 0 {
                        finalName = pair.0
                    } else {
                        let ns = pair.0 as NSString
                        let stem = ns.deletingPathExtension
                        let ext = ns.pathExtension
                        finalName = ext.isEmpty ? "\(stem)_\(count)" : "\(stem)_\(count).\(ext)"
                    }
                    let itemUti = "com.strilen.cineecatch.file.\(idx)"
                    pbItem[itemUti] = pair.1
                    manifest.append([finalName, itemUti])
                    totalBytes += pair.1.count
                }
                if let manifestData = try? JSONSerialization.data(withJSONObject: manifest, options: []) {
                    pbItem["com.strilen.cineecatch.share-manifest"] = manifestData
                    UIPasteboard.general.setItems([pbItem], options: [:])
                }
            }

            if savedToGroupCount > 0 || !collected.isEmpty {
                if let hostUrl = URL(string: "cineecatch://share-import") {
                    self.openHostApp(hostUrl)
                }
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
                self.finishExtension()
            }
        }
    }

    private func openHostApp(_ url: URL) {
        var responder: UIResponder? = self
        let openOptSel = NSSelectorFromString("openURL:options:completionHandler:")
        let openSel = NSSelectorFromString("openURL:")
        while let r = responder {
            if r.responds(to: openOptSel) {
                typealias OpenFn = @convention(c) (AnyObject, Selector, NSURL, NSDictionary, AnyObject?) -> Void
                let imp = r.method(for: openOptSel)
                let fn = unsafeBitCast(imp, to: OpenFn.self)
                fn(r, openOptSel, url as NSURL, [:], nil)
                return
            }
            if r.responds(to: openSel) {
                _ = r.perform(openSel, with: url)
                return
            }
            responder = r.next
        }
    }

    private func finishExtension() {
        extensionContext?.completeRequest(returningItems: nil, completionHandler: nil)
    }
}
