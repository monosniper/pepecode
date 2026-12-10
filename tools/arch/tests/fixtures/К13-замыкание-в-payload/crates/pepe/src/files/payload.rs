// Видимость не нужна разбору: образец про замыкание типов, не про К6.
struct Payload {
    f: Box<dyn FnOnce() + Send>,
}
