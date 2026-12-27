// Draw with the exact shader sources in the installed app. A valid Metal
// library can still produce an empty world if its uniform slots are swapped.
import Foundation
import Metal

guard let gpu = MTLCreateSystemDefaultDevice() else {
    print("No Metal device on this host. Skipping the offscreen terrain draw.")
    exit(0)
}
let directory = URL(fileURLWithPath: CommandLine.arguments[1])
func shader(_ stage: String) throws -> MTLFunction {
    let path = directory.appendingPathComponent("terrain.\(stage).metal")
    let source = try String(contentsOf: path, encoding: .utf8)
    return try gpu.makeLibrary(source: source, options: nil).makeFunction(name: "main0")!
}

let format = MTLPixelFormat.rgba8Unorm
let pipeline = MTLRenderPipelineDescriptor()
pipeline.vertexFunction = try shader("vert")
pipeline.fragmentFunction = try shader("frag")
pipeline.colorAttachments[0].pixelFormat = format
let layout = MTLVertexDescriptor()
for i in 0..<8 {
    layout.attributes[i].format = i == 7 ? .uint4 : .float4
    layout.attributes[i].offset = i * 16
    layout.attributes[i].bufferIndex = 14
}
layout.layouts[14].stride = 128
layout.layouts[14].stepFunction = .perInstance
layout.layouts[14].stepRate = 1
pipeline.vertexDescriptor = layout
let state = try gpu.makeRenderPipelineState(descriptor: pipeline)

func texture(_ size: Int, _ usage: MTLTextureUsage) -> MTLTexture {
    let info = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: format, width: size, height: size, mipmapped: false)
    info.usage = usage
    info.storageMode = .shared
    return gpu.makeTexture(descriptor: info)!
}
let target = texture(16, .renderTarget)
let atlas = texture(1, .shaderRead)
var white = UInt32.max
atlas.replace(region: MTLRegionMake2D(0, 0, 1, 1), mipmapLevel: 0, withBytes: &white, bytesPerRow: 4)
let pass = MTLRenderPassDescriptor()
pass.colorAttachments[0].texture = target
pass.colorAttachments[0].loadAction = .clear
pass.colorAttachments[0].storeAction = .store
let queue = gpu.makeCommandQueue()!
let commands = queue.makeCommandBuffer()!
let encoder = commands.makeRenderCommandEncoder(descriptor: pass)!
encoder.setRenderPipelineState(state)

// Skip the empty first instance, as when culling. The left half uses
// the flat light at 240. The right half has sky 4, block 1 and full AO.
var quads = [Float](repeating: 0, count: 96)
quads[32..<44] = [-1, 0, 0, -1, -1, -1, 1, 1, -1, -1, -1, -1]
quads[52..<56] = [1, 1, 1, 240]
quads[64..<76] = [0, 1, 1, 0, -1, -1, 1, 1, -1, -1, -1, -1]
quads[84..<88] = [1, 1, 1, 240]
for i in 92..<96 { quads[i] = Float(bitPattern: 0x00ff1040) }
var camera = [Float](repeating: 0, count: 24)
for i in [0, 5, 10, 15, 16, 17, 23] { camera[i] = 1 }
var light = [Float](repeating: 0, count: 1024)
light[260..<264] = [1, 0.5, 0.25, 1]
light[960..<964] = [0.25, 1, 0.5, 1]
var environment = [Float](repeating: 0, count: 32)
environment[3] = 0.125
environment[7] = 10
encoder.setVertexBytes(quads, length: 384, index: 14)
encoder.setVertexBytes(camera, length: 96, index: 0)
encoder.setVertexBuffer(gpu.makeBuffer(bytes: light, length: 4096, options: .storageModeShared), offset: 0, index: 1)
encoder.setFragmentBytes(environment, length: 128, index: 0)
encoder.setFragmentTexture(atlas, index: 0)
encoder.setFragmentSamplerState(gpu.makeSamplerState(descriptor: MTLSamplerDescriptor()), index: 0)
encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: 2, baseInstance: 1)
encoder.endEncoding()
commands.commit()
commands.waitUntilCompleted()
precondition(commands.status == .completed, String(describing: commands.error))
var pixels = [UInt8](repeating: 0, count: 16 * 16 * 4)
target.getBytes(&pixels, bytesPerRow: 64, from: MTLRegionMake2D(0, 0, 16, 16), mipmapLevel: 0)
for i in stride(from: 0, to: pixels.count, by: 4) {
    let expected = (i / 4) % 16 < 8 ? [64, 255, 128, 255] : [255, 128, 64, 255]
    for c in 0..<4 {
        precondition(abs(Int(pixels[i + c]) - expected[c]) <= 1, "Missing or mislit terrain")
    }
}
print("Metal terrain draw passed on \(gpu.name)")
